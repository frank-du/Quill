use crate::{
    diagnostics::LogEvent, new_id, tool::ToolRegistry, Error, ErrorKind, Message, MessageContent,
    ModelReply, ModelRequest, ToolCall, ToolDescriptor, TurnRequest, TurnResult,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HarnessConfig {
    pub max_tool_calls: usize,
    pub tool_timeout_ms: u64,
    pub logging_enabled: bool,
    pub console_logging_enabled: bool,
}

impl Default for HarnessConfig {
    fn default() -> Self {
        Self {
            max_tool_calls: 4,
            tool_timeout_ms: 30_000,
            logging_enabled: false,
            console_logging_enabled: false,
        }
    }
}

/// Capabilities the host opts into for one turn.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RunOptions {
    pub turn_events: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum TurnEventKind {
    #[serde(rename = "tool_started")]
    Started,
    #[serde(rename = "tool_succeeded")]
    Succeeded,
    #[serde(rename = "tool_failed")]
    Failed,
    #[serde(rename = "tool_timed_out")]
    TimedOut,
    #[serde(rename = "tool_cancelled")]
    Cancelled,
}

/// A lifecycle event for a dispatched tool, independent of diagnostic logs.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnEvent {
    pub kind: TurnEventKind,
    pub session_id: String,
    pub turn_id: String,
    pub tool_call_id: String,
    pub tool_name: String,
}

/// The host executes actions on its own scheduler. Operation identifiers
/// belong to one model, tool or HTTP request, even across turns.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Action {
    Generate {
        operation_id: String,
        request: ModelRequest,
    },
    ExecuteTool {
        operation_id: String,
        call: ToolCall,
        request: TurnRequest,
        timeout_ms: u64,
    },
    Partial {
        turn_id: String,
        text: String,
    },
    ReplayPartial {
        replay_id: String,
        text: String,
    },
    Http {
        request: crate::mcp::HttpRequest,
    },
    ScheduleTimeout {
        operation_id: String,
        timeout_ms: u64,
    },
    CancelTimer {
        operation_id: String,
    },
    McpDiscoveryFinished {
        discovery_id: String,
        server_id: String,
        tools: Option<Vec<crate::mcp::McpTool>>,
        error: Option<Error>,
    },
    CancelOperation {
        operation_id: String,
    },
    Log {
        event: LogEvent,
    },
    TurnEvent {
        event: TurnEvent,
    },
    TurnFinished {
        turn_id: String,
        result: Option<TurnResult>,
        error: Option<Error>,
    },
    ReplayFinished {
        replay_id: String,
        reply: Option<ModelReply>,
        error: Option<Error>,
    },
}

struct ActiveTurn {
    request: TurnRequest,
    added: Vec<Message>,
    tools: Vec<ToolDescriptor>,
    pending: Pending,
    config: HarnessConfig,
    options: RunOptions,
    model_calls: usize,
    tool_calls: usize,
    tool_call_ids: HashSet<String>,
    draft: String,
    started: Instant,
}

enum Pending {
    Model {
        id: String,
        started: Instant,
    },
    Tool {
        id: String,
        call: ToolCall,
        started: Instant,
    },
}

impl Pending {
    fn id(&self) -> &str {
        match self {
            Self::Model { id, .. } | Self::Tool { id, .. } => id,
        }
    }
}

struct Replay {
    id: String,
    operation_id: String,
    draft: String,
    started: Instant,
}

impl ActiveTurn {
    fn tool_event(&self, actions: &mut Vec<Action>, kind: TurnEventKind, call: &ToolCall) {
        if self.options.turn_events {
            actions.push(Action::TurnEvent {
                event: TurnEvent {
                    kind,
                    session_id: self.request.session_id.clone(),
                    turn_id: self.request.turn_id.clone(),
                    tool_call_id: call.tool_call_id.clone(),
                    tool_name: call.name.clone(),
                },
            });
        }
    }

    fn log(&self, actions: &mut Vec<Action>, name: &str, details: impl FnOnce() -> Value) {
        if self.config.logging_enabled {
            emit(
                actions,
                &self.config,
                LogEvent::turn(
                    name,
                    &self.request.session_id,
                    &self.request.turn_id,
                    details(),
                ),
            );
        }
    }

    fn model_action(&mut self, actions: &mut Vec<Action>) {
        let id = new_id();
        self.pending = Pending::Model {
            id: id.clone(),
            started: Instant::now(),
        };
        self.draft.clear();
        self.model_calls += 1;
        let request = ModelRequest {
            messages: self
                .request
                .history
                .iter()
                .chain(&self.added)
                .cloned()
                .collect(),
            context: self.request.context.clone(),
            tools: if self.tool_calls >= self.config.max_tool_calls {
                Vec::new()
            } else {
                self.tools.clone()
            },
        };
        self.log(
            actions,
            "model.start",
            || json!({"step": self.model_calls, "request": request}),
        );
        actions.push(Action::Generate {
            operation_id: id,
            request,
        });
    }

    fn append_tool_result(&mut self, call: &ToolCall, data: Map<String, Value>) {
        self.added.push(Message::new(
            &self.request.turn_id,
            MessageContent::Tool {
                tool_call_id: call.tool_call_id.clone(),
                name: call.name.clone(),
                data,
            },
        ));
    }
}

fn tool_failure(code: &str, message: &str) -> Map<String, Value> {
    Map::from_iter([
        ("isError".into(), Value::Bool(true)),
        ("error".into(), json!({"code": code, "message": message})),
    ])
}

pub(crate) fn emit(actions: &mut Vec<Action>, config: &HarnessConfig, event: LogEvent) {
    if config.logging_enabled {
        if config.console_logging_enabled {
            eprintln!(
                "[Quill] {}",
                serde_json::to_string(&event).unwrap_or_default()
            );
        }
        actions.push(Action::Log { event });
    }
}

/// A single active turn or model replay. All methods are synchronous state
/// transitions; hosting threads, transports and callbacks stay outside.
pub struct Harness {
    registry: ToolRegistry,
    config: HarnessConfig,
    active: Option<ActiveTurn>,
    replay: Option<Replay>,
}

impl Harness {
    pub fn new(tools: Vec<ToolDescriptor>) -> Result<Self, Error> {
        Self::with_config(tools, HarnessConfig::default())
    }

    pub fn with_config(tools: Vec<ToolDescriptor>, config: HarnessConfig) -> Result<Self, Error> {
        validate_config(&config)?;
        Ok(Self {
            registry: ToolRegistry::new(tools)?,
            config,
            active: None,
            replay: None,
        })
    }

    pub fn is_busy(&self) -> bool {
        self.active.is_some() || self.replay.is_some()
    }
    pub fn config(&self) -> &HarnessConfig {
        &self.config
    }

    pub fn configure(&mut self, config: HarnessConfig) -> Result<(), Error> {
        self.require_idle()?;
        validate_config(&config)?;
        self.config = config;
        Ok(())
    }

    pub fn replace_tools(&mut self, tools: Vec<ToolDescriptor>) -> Result<(), Error> {
        self.require_idle()?;
        self.registry = ToolRegistry::new(tools)?;
        Ok(())
    }

    fn require_idle(&self) -> Result<(), Error> {
        if self.is_busy() {
            return Err(Error::new(ErrorKind::Busy, "Execution already active"));
        }
        Ok(())
    }

    pub fn start(&mut self, request: TurnRequest) -> Result<Vec<Action>, Error> {
        self.start_with_options(request, RunOptions::default())
    }

    pub fn start_with_options(
        &mut self,
        request: TurnRequest,
        options: RunOptions,
    ) -> Result<Vec<Action>, Error> {
        self.require_idle()?;
        if request.session_id.is_empty()
            || request.turn_id.is_empty()
            || request.input.trim().is_empty()
        {
            return Err(Error::new(
                ErrorKind::InvalidRequest,
                "Turn IDs and user input are required",
            ));
        }
        let user = Message::new(
            &request.turn_id,
            MessageContent::User {
                text: request.input.clone(),
            },
        );
        let tools = self.registry.allowed(&request.tool_names);
        let mut turn = ActiveTurn {
            request,
            added: vec![user],
            tools,
            pending: Pending::Model {
                id: String::new(),
                started: Instant::now(),
            },
            config: self.config.clone(),
            options,
            model_calls: 0,
            tool_calls: 0,
            tool_call_ids: HashSet::new(),
            draft: String::new(),
            started: Instant::now(),
        };
        let mut actions = Vec::new();
        turn.log(&mut actions, "turn.start", || json!({"historyCount": turn.request.history.len(), "input": turn.request.input, "maxToolCalls": turn.config.max_tool_calls, "messageId": turn.added[0].message_id}));
        turn.model_action(&mut actions);
        self.active = Some(turn);
        Ok(actions)
    }

    pub fn model_partial(&mut self, operation_id: &str, text: String) -> Vec<Action> {
        if let Some(replay) = self
            .replay
            .as_mut()
            .filter(|replay| replay.operation_id == operation_id)
        {
            replay.draft = text.clone();
            return vec![Action::ReplayPartial {
                replay_id: replay.id.clone(),
                text,
            }];
        }
        let Some(turn) = &mut self.active else {
            return Vec::new();
        };
        if !matches!(&turn.pending, Pending::Model { id, .. } if id == operation_id) {
            return Vec::new();
        }
        turn.draft = text.clone();
        vec![Action::Partial {
            turn_id: turn.request.turn_id.clone(),
            text,
        }]
    }

    pub fn model_completed(
        &mut self,
        operation_id: &str,
        reply: Result<ModelReply, Error>,
    ) -> Vec<Action> {
        self.model_completed_with_diagnostics(operation_id, reply, None)
    }

    pub fn model_completed_with_diagnostics(
        &mut self,
        operation_id: &str,
        reply: Result<ModelReply, Error>,
        diagnostics: Option<Value>,
    ) -> Vec<Action> {
        if self
            .replay
            .as_ref()
            .is_some_and(|replay| replay.operation_id == operation_id)
        {
            return self.finish_replay(reply, diagnostics);
        }
        let Some(turn) = &mut self.active else {
            return Vec::new();
        };
        let Pending::Model { id, started } = &turn.pending else {
            return Vec::new();
        };
        if id != operation_id {
            return Vec::new();
        }
        let mut actions = Vec::new();
        turn.log(&mut actions, "model.end", || {
            let mut details = model_details(&reply, &turn.draft, *started, diagnostics);
            details["step"] = json!(turn.model_calls);
            details
        });
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => {
                actions.extend(self.finish(Err(error)));
                return actions;
            }
        };
        let Some(call) = reply.tool_call else {
            actions.extend(self.finish(Ok(reply.text)));
            return actions;
        };
        if !turn.draft.is_empty() {
            actions.push(Action::Partial {
                turn_id: turn.request.turn_id.clone(),
                text: String::new(),
            });
        }
        let error = if turn.tool_calls >= turn.config.max_tool_calls || turn.tools.is_empty() {
            Some(Error::new(
                ErrorKind::ToolLimit,
                "No tool calls are available for this model request",
            ))
        } else if call.tool_call_id.trim().is_empty()
            || turn.tool_call_ids.contains(&call.tool_call_id)
            || call.name.trim().is_empty()
        {
            Some(Error::new(
                ErrorKind::InvalidArguments,
                "Tool call requires a unique ID and a name",
            ))
        } else {
            None
        };
        if let Some(error) = error {
            turn.log(&mut actions, "tool.rejected", || json!({"name":call.name, "toolCallId":call.tool_call_id, "arguments":call.arguments, "error":error}));
            actions.extend(self.finish(Err(error)));
            return actions;
        }
        turn.tool_call_ids.insert(call.tool_call_id.clone());
        turn.added
            .push(Message::tool_call(&turn.request.turn_id, &call));
        turn.tool_calls += 1;
        let failure = match turn.tools.iter().find(|tool| tool.name == call.name) {
            None => Some(tool_failure(
                "tool_unavailable",
                "This tool is unavailable in this turn.",
            )),
            Some(tool) if !tool.accepts_arguments(&call.arguments) => Some(tool_failure(
                "invalid_arguments",
                "Tool arguments do not match the parameter schema.",
            )),
            Some(_) => None,
        };
        if let Some(failure) = failure {
            turn.log(&mut actions, "tool.rejected", || json!({"step":turn.tool_calls,"name":call.name,"toolCallId":call.tool_call_id,"arguments":call.arguments,"returnedToModel":true,"error":failure["error"]}));
            turn.append_tool_result(&call, failure);
            turn.model_action(&mut actions);
            return actions;
        }
        let id = new_id();
        turn.pending = Pending::Tool {
            id: id.clone(),
            call: call.clone(),
            started: Instant::now(),
        };
        turn.tool_event(&mut actions, TurnEventKind::Started, &call);
        turn.log(&mut actions, "tool.start", || json!({"step":turn.tool_calls,"name":call.name,"toolCallId":call.tool_call_id,"arguments":call.arguments}));
        actions.push(Action::ExecuteTool {
            operation_id: id,
            call,
            request: turn.request.clone(),
            timeout_ms: turn.config.tool_timeout_ms,
        });
        actions
    }

    pub fn tool_completed(
        &mut self,
        operation_id: &str,
        result: Result<Map<String, Value>, Error>,
    ) -> Vec<Action> {
        let Some(turn) = &mut self.active else {
            return Vec::new();
        };
        let Pending::Tool { id, call, started } = &turn.pending else {
            return Vec::new();
        };
        if id != operation_id {
            return Vec::new();
        }
        if started.elapsed() >= Duration::from_millis(turn.config.tool_timeout_ms) {
            return self.tool_timeout(operation_id);
        }
        let mut actions = Vec::new();
        let data = match result {
            Ok(data) => {
                let kind = if data.get("isError") == Some(&Value::Bool(true)) {
                    TurnEventKind::Failed
                } else {
                    TurnEventKind::Succeeded
                };
                turn.tool_event(&mut actions, kind, call);
                turn.log(&mut actions, "tool.end", || json!({"step":turn.tool_calls,"name":call.name,"toolCallId":call.tool_call_id,"data":data,"seconds":started.elapsed().as_secs_f64()}));
                data
            }
            Err(error) => {
                let kind = match error.kind {
                    ErrorKind::Cancelled => TurnEventKind::Cancelled,
                    ErrorKind::ToolTimeout => TurnEventKind::TimedOut,
                    _ => TurnEventKind::Failed,
                };
                turn.tool_event(&mut actions, kind, call);
                let terminal = matches!(error.kind, ErrorKind::Cancelled | ErrorKind::ToolTimeout);
                turn.log(&mut actions, "tool.error", || json!({"step":turn.tool_calls,"name":call.name,"toolCallId":call.tool_call_id,"message":error.message,"returnedToModel":!terminal}));
                if terminal {
                    actions.extend(self.finish(Err(error)));
                    return actions;
                }
                if error.kind == ErrorKind::InvalidResult {
                    tool_failure(
                        "invalid_tool_result",
                        "The tool returned an invalid result.",
                    )
                } else {
                    tool_failure("tool_failed", "The tool could not complete the request.")
                }
            }
        };
        let call = call.clone();
        turn.append_tool_result(&call, data);
        turn.model_action(&mut actions);
        actions
    }

    /// Called by the host's one-shot timer. An already completed or stale timer
    /// is ignored. Completion also checks elapsed time to catch a delayed timer.
    pub fn tool_timeout(&mut self, operation_id: &str) -> Vec<Action> {
        let Some(turn) = &self.active else {
            return Vec::new();
        };
        let Pending::Tool { id, call, .. } = &turn.pending else {
            return Vec::new();
        };
        if id != operation_id {
            return Vec::new();
        }
        let mut actions = vec![Action::CancelOperation {
            operation_id: id.clone(),
        }];
        turn.tool_event(&mut actions, TurnEventKind::TimedOut, call);
        turn.log(&mut actions, "tool.timeout", || json!({"step":turn.tool_calls,"name":call.name,"toolCallId":call.tool_call_id,"seconds":(turn.config.tool_timeout_ms as f64)/1000.0}));
        actions.extend(self.finish(Err(Error::new(
            ErrorKind::ToolTimeout,
            "Tool execution timed out",
        ))));
        actions
    }

    /// Cancel only the identified turn or replay. A late cancel cannot affect a new run.
    pub fn cancel(&mut self, run_id: &str) -> Vec<Action> {
        if let Some(replay) = self.replay.as_ref().filter(|replay| replay.id == run_id) {
            let mut actions = vec![Action::CancelOperation {
                operation_id: replay.operation_id.clone(),
            }];
            actions.extend(self.finish_replay(Err(Error::cancelled()), None));
            return actions;
        }
        let Some(turn) = &self.active else {
            return Vec::new();
        };
        if turn.request.turn_id != run_id {
            return Vec::new();
        }
        let mut actions = vec![Action::CancelOperation {
            operation_id: turn.pending.id().to_owned(),
        }];
        match &turn.pending {
            Pending::Tool { call, .. } => {
                turn.tool_event(&mut actions, TurnEventKind::Cancelled, call);
                turn.log(&mut actions, "tool.cancelled", || json!({"step":turn.tool_calls,"name":call.name,"toolCallId":call.tool_call_id}));
            }
            Pending::Model { started, .. } => turn.log(&mut actions, "model.end", || json!({"step":turn.model_calls,"seconds":started.elapsed().as_secs_f64(),"text":turn.draft,"error":Error::cancelled()})),
        }
        actions.extend(self.finish(Err(Error::cancelled())));
        actions
    }

    pub fn replay(&mut self, request: ModelRequest) -> Result<(String, Vec<Action>), Error> {
        self.require_idle()?;
        let replay = Replay {
            id: new_id(),
            operation_id: new_id(),
            draft: String::new(),
            started: Instant::now(),
        };
        let mut actions = Vec::new();
        if self.config.logging_enabled {
            emit(
                &mut actions,
                &self.config,
                LogEvent::replay("replay.start", &replay.id, json!({"request":request})),
            );
        }
        actions.push(Action::Generate {
            operation_id: replay.operation_id.clone(),
            request,
        });
        let id = replay.id.clone();
        self.replay = Some(replay);
        Ok((id, actions))
    }

    fn finish_replay(
        &mut self,
        reply: Result<ModelReply, Error>,
        diagnostics: Option<Value>,
    ) -> Vec<Action> {
        let Some(replay) = self.replay.take() else {
            return Vec::new();
        };
        let mut actions = Vec::new();
        if self.config.logging_enabled {
            emit(
                &mut actions,
                &self.config,
                LogEvent::replay(
                    "replay.end",
                    &replay.id,
                    model_details(&reply, &replay.draft, replay.started, diagnostics),
                ),
            );
        }
        let (reply, error) = match reply {
            Ok(reply) => (Some(reply), None),
            Err(error) => (None, Some(error)),
        };
        actions.push(Action::ReplayFinished {
            replay_id: replay.id,
            reply,
            error,
        });
        actions
    }

    fn finish(&mut self, answer: Result<String, Error>) -> Vec<Action> {
        let Some(mut turn) = self.active.take() else {
            return Vec::new();
        };
        let turn_id = turn.request.turn_id.clone();
        let answer = answer.and_then(|text| {
            let text = text.trim().to_owned();
            if text.is_empty() {
                Err(Error::new(
                    ErrorKind::InvalidResult,
                    "Model returned an empty answer",
                ))
            } else {
                Ok(text)
            }
        });
        let (result, error) = match answer {
            Ok(answer) => {
                turn.added.push(Message::new(
                    &turn_id,
                    MessageContent::Assistant {
                        text: answer.clone(),
                    },
                ));
                (
                    Some(TurnResult {
                        session_id: turn.request.session_id.clone(),
                        turn_id: turn_id.clone(),
                        answer,
                        new_messages: std::mem::take(&mut turn.added),
                    }),
                    None,
                )
            }
            Err(error) => (None, Some(error)),
        };
        let mut actions = Vec::new();
        turn.log(&mut actions, "turn.end", || {
            let status = match &error { Some(error) if error.kind == ErrorKind::Cancelled => "cancelled", Some(_) => "error", None => "completed" };
            let mut details = json!({"status":status,"seconds":turn.started.elapsed().as_secs_f64(),"modelCalls":turn.model_calls,"toolCalls":turn.tool_calls});
            if let Some(error) = &error { details["error"] = json!(error); }
            if let Some(result) = &result { details["answer"] = json!(result.answer); details["messageId"] = json!(result.new_messages.last().and_then(|message| message.message_id.as_ref())); }
            details
        });
        actions.push(Action::TurnFinished {
            turn_id,
            result,
            error,
        });
        actions
    }
}

fn validate_config(config: &HarnessConfig) -> Result<(), Error> {
    if config.tool_timeout_ms == 0 {
        return Err(Error::new(
            ErrorKind::InvalidRequest,
            "Tool timeout must be positive",
        ));
    }
    Ok(())
}

fn model_details(
    reply: &Result<ModelReply, Error>,
    draft: &str,
    started: Instant,
    diagnostics: Option<Value>,
) -> Value {
    let mut details = json!({"seconds":started.elapsed().as_secs_f64(), "text":draft});
    match reply {
        Ok(reply) => {
            details["text"] = json!(reply.text);
            if let Some(call) = &reply.tool_call {
                details["toolCall"] = json!(call);
            }
        }
        Err(error) => details["error"] = json!(error),
    }
    if let Some(diagnostics) = diagnostics {
        details["diagnostics"] = diagnostics;
    }
    details
}
