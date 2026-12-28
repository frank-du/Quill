//! Coordinates dynamic MCP tools and the regular agent loop. The host uses the
//! same action stream for model, local tool, HTTP and timer callbacks.
use crate::{
    agent::emit,
    mcp::{model_tool_result, McpAction, McpClient, McpResult, McpStore},
    new_id, Action, Error, ErrorKind, Harness, HarnessConfig, LogEvent, ModelReply, ModelRequest,
    RunOptions, ToolDescriptor, TurnRequest,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};

const DISCOVERY_TIMEOUT_MS: u64 = 5_000;

struct Preparation {
    request: TurnRequest,
    options: RunOptions,
    pending: HashSet<String>,
    timer_id: String,
}

struct TurnIdentity {
    session_id: String,
    turn_id: String,
}
struct Route {
    server_id: String,
    tool_name: String,
}
struct RemoteCall {
    server_id: String,
    operation_id: String,
}
struct Discovery {
    id: String,
    server_id: String,
}

pub struct Runtime {
    harness: Harness,
    local_tools: Vec<ToolDescriptor>,
    store: McpStore,
    clients: BTreeMap<String, McpClient>,
    routes: BTreeMap<String, Route>,
    preparation: Option<Preparation>,
    turn: Option<TurnIdentity>,
    remote: Option<RemoteCall>,
    discovery: Option<Discovery>,
}

impl Runtime {
    pub fn new(
        tools: Vec<ToolDescriptor>,
        config: HarnessConfig,
        store: McpStore,
    ) -> Result<Self, Error> {
        Ok(Self {
            harness: Harness::with_config(tools.clone(), config)?,
            local_tools: tools,
            store,
            clients: BTreeMap::new(),
            routes: BTreeMap::new(),
            preparation: None,
            turn: None,
            remote: None,
            discovery: None,
        })
    }

    pub fn is_busy(&self) -> bool {
        self.turn.is_some() || self.discovery.is_some() || self.harness.is_busy()
    }
    pub fn store(&self) -> &McpStore {
        &self.store
    }
    pub fn config(&self) -> &HarnessConfig {
        self.harness.config()
    }

    fn idle(&self) -> Result<(), Error> {
        if self.is_busy() {
            return Err(Error::new(ErrorKind::Busy, "Runtime is busy"));
        }
        Ok(())
    }

    pub fn configure(&mut self, config: HarnessConfig) -> Result<(), Error> {
        self.idle()?;
        self.harness.configure(config)
    }
    pub fn replace_tools(&mut self, tools: Vec<ToolDescriptor>) -> Result<(), Error> {
        self.idle()?;
        self.harness.replace_tools(tools.clone())?;
        self.local_tools = tools;
        Ok(())
    }
    pub fn replace_store(&mut self, store: McpStore) -> Result<(), Error> {
        self.idle()?;
        self.store = store;
        Ok(())
    }
    pub fn store_mut(&mut self) -> Result<&mut McpStore, Error> {
        self.idle()?;
        Ok(&mut self.store)
    }

    /// Local tool names are the caller's allowlist. Selected MCP tools are added
    /// automatically after cache lookup/discovery, then share the same budget.
    pub fn start(&mut self, request: TurnRequest) -> Result<Vec<Action>, Error> {
        self.start_with_options(request, RunOptions::default())
    }

    pub fn start_with_options(
        &mut self,
        request: TurnRequest,
        options: RunOptions,
    ) -> Result<Vec<Action>, Error> {
        self.idle()?;
        options.validate()?;
        if request.session_id.is_empty()
            || request.turn_id.is_empty()
            || request.input.trim().is_empty()
        {
            return Err(Error::new(
                ErrorKind::InvalidRequest,
                "Turn IDs and user input are required",
            ));
        }
        let missing: Vec<_> = self
            .store
            .servers()
            .iter()
            .filter(|server| server.needs_discovery())
            .map(|server| server.server_id.clone())
            .collect();
        self.turn = Some(TurnIdentity {
            session_id: request.session_id.clone(),
            turn_id: request.turn_id.clone(),
        });
        if missing.is_empty() {
            return Ok(self.start_turn(request, options));
        }
        let timer_id = new_id();
        self.preparation = Some(Preparation {
            request,
            options,
            pending: missing.iter().cloned().collect(),
            timer_id: timer_id.clone(),
        });
        let mut actions = vec![Action::ScheduleTimeout {
            operation_id: timer_id,
            timeout_ms: DISCOVERY_TIMEOUT_MS,
        }];
        for server_id in missing {
            let discovered = self.client(&server_id).and_then(McpClient::discover);
            let steps = match discovered {
                Ok(steps) => steps,
                Err(error) => vec![McpAction::Finished(Err(error))],
            };
            actions.extend(self.process_mcp(&server_id, steps));
        }
        Ok(actions)
    }

    fn start_turn(&mut self, mut request: TurnRequest, options: RunOptions) -> Vec<Action> {
        let mut registry = self.local_tools.clone();
        self.routes.clear();
        for server in self.store.servers() {
            for tool in server.selected_tools() {
                if let Some(descriptor) = tool.descriptor(&server.server_id) {
                    request.tool_names.push(descriptor.name.clone());
                    self.routes.insert(
                        descriptor.name.clone(),
                        Route {
                            server_id: server.server_id.clone(),
                            tool_name: tool.name.clone(),
                        },
                    );
                    registry.push(descriptor);
                }
            }
        }
        let turn_id = request.turn_id.clone();
        match self
            .harness
            .replace_tools(registry)
            .and_then(|()| self.harness.start_with_options(request, options))
        {
            Ok(actions) => self.process_harness(actions),
            Err(error) => self.process_harness(vec![Action::TurnFinished {
                turn_id,
                result: None,
                error: Some(error),
            }]),
        }
    }

    pub fn discover(&mut self, server_id: &str) -> Result<(String, Vec<Action>), Error> {
        self.idle()?;
        let id = new_id();
        let steps = self.client(server_id)?.discover()?;
        self.discovery = Some(Discovery {
            id: id.clone(),
            server_id: server_id.to_owned(),
        });
        Ok((id, self.process_mcp(server_id, steps)))
    }

    fn client(&mut self, server_id: &str) -> Result<&mut McpClient, Error> {
        if !self.clients.contains_key(server_id) {
            let server = self
                .store
                .get(server_id)
                .ok_or_else(|| Error::new(ErrorKind::Mcp, "Unknown MCP Server"))?;
            let mut client = McpClient::new(&server.endpoint)?;
            client.set_logging(self.harness.config().logging_enabled);
            self.clients.insert(server_id.to_owned(), client);
        }
        self.clients
            .get_mut(server_id)
            .ok_or_else(|| Error::new(ErrorKind::Mcp, "MCP client unavailable"))
    }

    fn close_clients(&mut self) -> Vec<Action> {
        let clients = std::mem::take(&mut self.clients);
        clients
            .into_values()
            .filter_map(|mut client| {
                client
                    .close()
                    .ok()
                    .flatten()
                    .map(|request| Action::Http { request })
            })
            .collect()
    }

    pub fn model_partial(&mut self, id: &str, text: String) -> Vec<Action> {
        self.harness.model_partial(id, text)
    }
    pub fn model_completed(
        &mut self,
        id: &str,
        reply: Result<ModelReply, Error>,
        diagnostics: Option<Value>,
    ) -> Vec<Action> {
        self.model_completed_with_usage(id, reply, diagnostics, None)
    }

    pub fn model_completed_with_usage(
        &mut self,
        id: &str,
        reply: Result<ModelReply, Error>,
        diagnostics: Option<Value>,
        actual_input_tokens: Option<u64>,
    ) -> Vec<Action> {
        let actions =
            self.harness
                .model_completed_with_usage(id, reply, diagnostics, actual_input_tokens);
        self.process_harness(actions)
    }

    pub fn context_measured(
        &mut self,
        id: &str,
        result: Result<Option<u64>, Error>,
    ) -> Vec<Action> {
        let actions = self.harness.context_measured(id, result);
        self.process_harness(actions)
    }
    pub fn tool_completed(
        &mut self,
        id: &str,
        result: Result<Map<String, Value>, Error>,
    ) -> Vec<Action> {
        // Remote tools complete only through their protocol response.
        if self
            .remote
            .as_ref()
            .is_some_and(|remote| remote.operation_id == id)
        {
            return Vec::new();
        }
        let actions = self.harness.tool_completed(id, result);
        self.process_harness(actions)
    }
    pub fn replay(&mut self, request: ModelRequest) -> Result<(String, Vec<Action>), Error> {
        self.idle()?;
        self.harness.replay(request)
    }

    pub fn timeout(&mut self, id: &str) -> Vec<Action> {
        if self
            .preparation
            .as_ref()
            .is_some_and(|prep| prep.timer_id == id)
        {
            let prep = self.preparation.take().expect("matched preparation");
            let mut actions = Vec::new();
            for server_id in prep.pending {
                actions.extend(self.cancel_client(&server_id));
            }
            actions.extend(self.start_turn(prep.request, prep.options));
            return actions;
        }
        let actions = self.harness.tool_timeout(id);
        self.process_harness(actions)
    }

    pub fn cancel(&mut self, id: &str) -> Vec<Action> {
        if self
            .preparation
            .as_ref()
            .is_some_and(|prep| prep.request.turn_id == id)
        {
            let prep = self.preparation.take().expect("matched preparation");
            let mut actions = vec![Action::CancelTimer {
                operation_id: prep.timer_id,
            }];
            for server_id in prep.pending {
                actions.extend(self.cancel_client(&server_id));
            }
            actions.extend(self.process_harness(vec![Action::TurnFinished {
                turn_id: id.into(),
                result: None,
                error: Some(Error::cancelled()),
            }]));
            return actions;
        }
        if let Some(discovery) = self
            .discovery
            .as_ref()
            .filter(|discovery| discovery.id == id)
        {
            let server_id = discovery.server_id.clone();
            let steps = self
                .clients
                .get_mut(&server_id)
                .map(McpClient::cancel)
                .unwrap_or_default();
            return self.process_mcp(&server_id, steps);
        }
        let actions = self.harness.cancel(id);
        self.process_harness(actions)
    }

    pub fn http_head(
        &mut self,
        id: &str,
        status: u16,
        headers: BTreeMap<String, String>,
    ) -> Vec<Action> {
        self.http_event(id, |client| client.http_head(id, status, headers))
    }
    pub fn http_data(&mut self, id: &str, data: &[u8]) -> Vec<Action> {
        self.http_event(id, |client| client.http_data(id, data))
    }
    pub fn http_finished(&mut self, id: &str) -> Vec<Action> {
        self.http_event(id, |client| client.http_finished(id))
    }
    pub fn http_failed(&mut self, id: &str, error: Error) -> Vec<Action> {
        self.http_event(id, |client| client.http_failed(id, error))
    }

    fn http_event(
        &mut self,
        id: &str,
        feed: impl FnOnce(&mut McpClient) -> Vec<McpAction>,
    ) -> Vec<Action> {
        let Some((server_id, client)) = self
            .clients
            .iter_mut()
            .find(|(_, client)| client.owns_request(id))
        else {
            return Vec::new();
        };
        let server_id = server_id.clone();
        let steps = feed(client);
        self.process_mcp(&server_id, steps)
    }

    fn process_harness(&mut self, steps: Vec<Action>) -> Vec<Action> {
        let mut actions = Vec::new();
        for step in steps {
            match step {
                Action::ExecuteTool {
                    ref operation_id,
                    ref call,
                    timeout_ms,
                    ..
                } if self.routes.contains_key(&call.name) => {
                    let route = &self.routes[&call.name];
                    let server_id = route.server_id.clone();
                    let tool_name = route.tool_name.clone();
                    self.remote = Some(RemoteCall {
                        server_id: server_id.clone(),
                        operation_id: operation_id.clone(),
                    });
                    actions.push(Action::ScheduleTimeout {
                        operation_id: operation_id.clone(),
                        timeout_ms,
                    });
                    let result = self
                        .client(&server_id)
                        .and_then(|client| client.call(tool_name, call.arguments.clone()));
                    let steps = match result {
                        Ok(steps) => steps,
                        Err(error) => vec![McpAction::Finished(Err(error))],
                    };
                    actions.extend(self.process_mcp(&server_id, steps));
                }
                Action::CancelOperation { ref operation_id }
                    if self
                        .remote
                        .as_ref()
                        .is_some_and(|remote| &remote.operation_id == operation_id) =>
                {
                    let remote = self.remote.take().expect("matched remote call");
                    actions.push(Action::CancelTimer {
                        operation_id: remote.operation_id,
                    });
                    actions.extend(self.cancel_client(&remote.server_id));
                }
                Action::TurnFinished { .. } => {
                    actions.extend(self.close_clients());
                    self.turn = None;
                    self.routes.clear();
                    actions.push(step);
                }
                _ => actions.push(step),
            }
        }
        actions
    }

    fn cancel_client(&mut self, server_id: &str) -> Vec<Action> {
        let steps = self
            .clients
            .get_mut(server_id)
            .map(McpClient::cancel)
            .unwrap_or_default();
        self.process_mcp(
            server_id,
            steps
                .into_iter()
                .filter(|step| !matches!(step, McpAction::Finished(_)))
                .collect(),
        )
    }

    fn process_mcp(&mut self, server_id: &str, steps: Vec<McpAction>) -> Vec<Action> {
        let mut actions = Vec::new();
        for step in steps {
            match step {
                McpAction::Http(request) => actions.push(Action::Http { request }),
                McpAction::CancelHttp(operation_id) => {
                    actions.push(Action::CancelOperation { operation_id })
                }
                McpAction::Log { name, mut details } => {
                    details["serverId"] = json!(server_id);
                    let event = if let Some(turn) = &self.turn {
                        LogEvent::turn(name, &turn.session_id, &turn.turn_id, details)
                    } else {
                        if let Some(discovery) = &self.discovery {
                            details["discoveryId"] = json!(discovery.id);
                        }
                        LogEvent::unscoped(name, details)
                    };
                    emit(&mut actions, self.harness.config(), event);
                }
                McpAction::Finished(result) => actions.extend(self.mcp_finished(server_id, result)),
            }
        }
        actions
    }

    fn mcp_finished(&mut self, server_id: &str, result: Result<McpResult, Error>) -> Vec<Action> {
        if self
            .remote
            .as_ref()
            .is_some_and(|remote| remote.server_id == server_id)
        {
            let remote = self.remote.take().expect("matched remote call");
            let mut actions = vec![Action::CancelTimer {
                operation_id: remote.operation_id.clone(),
            }];
            let result = match result {
                Ok(McpResult::ToolResult(result)) => Ok(model_tool_result(&result)),
                Err(error)
                    if matches!(error.kind, ErrorKind::Cancelled | ErrorKind::ToolTimeout) =>
                {
                    Err(error)
                }
                Err(error) => Ok(Map::from_iter([
                    ("isError".into(), Value::Bool(true)),
                    ("message".into(), Value::String(error.message)),
                ])),
                Ok(_) => Err(Error::new(ErrorKind::Mcp, "Unexpected MCP call result")),
            };
            let steps = self.harness.tool_completed(&remote.operation_id, result);
            actions.extend(self.process_harness(steps));
            return actions;
        }
        let result = match result {
            Ok(McpResult::Tools(tools)) => {
                self.store.cache(server_id, tools.clone()).map(|()| tools)
            }
            Ok(_) => Err(Error::new(
                ErrorKind::Mcp,
                "Unexpected MCP discovery result",
            )),
            Err(error) => Err(error),
        };
        if self
            .discovery
            .as_ref()
            .is_some_and(|discovery| discovery.server_id == server_id)
        {
            let discovery = self.discovery.take().expect("matched discovery");
            let (tools, error) = match result {
                Ok(tools) => (Some(tools), None),
                Err(error) => (None, Some(error)),
            };
            let mut actions = self.close_clients();
            actions.push(Action::McpDiscoveryFinished {
                discovery_id: discovery.id,
                server_id: server_id.to_owned(),
                tools,
                error,
            });
            return actions;
        }
        if let Some(prep) = &mut self.preparation {
            prep.pending.remove(server_id);
            if prep.pending.is_empty() {
                let prep = self.preparation.take().expect("completed preparation");
                let mut actions = vec![Action::CancelTimer {
                    operation_id: prep.timer_id,
                }];
                actions.extend(self.start_turn(prep.request, prep.options));
                return actions;
            }
        }
        Vec::new()
    }
}
