use crate::{
    context::{complete_turns, Selection, SelectionStep},
    diagnostics::LogEvent,
    new_id,
    tool::ToolRegistry,
    ContextBudget, ContextBudgetReport, Error, ErrorKind, Message, MessageContent, ModelReply,
    ModelRequest, ToolCall, ToolDescriptor, TurnRequest, TurnResult,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::HashSet,
    ops::Range,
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
    pub context_budget: Option<ContextBudget>,
}

impl RunOptions {
    pub(crate) fn validate(&self) -> Result<(), Error> {
        self.context_budget.map_or(Ok(()), ContextBudget::validate)
    }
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
    MeasureContext {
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
    history_turns: Vec<Range<usize>>,
    context_report: Option<ContextBudgetReport>,
    model_calls: usize,
    tool_calls: usize,
    tool_call_ids: HashSet<String>,
    draft: String,
    started: Instant,
}

enum Pending {
    Measure {
        id: String,
        selection: Selection,
    },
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
            Self::Measure { id, .. } | Self::Model { id, .. } | Self::Tool { id, .. } => id,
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
        self.context_report = None;
        if self.options.context_budget.is_some() {
            self.measure_context(actions, Selection::default());
        } else {
            let request = self.model_request(self.request.history.clone(), false);
            self.generate(actions, request, None);
        }
    }

    fn model_request(&self, mut messages: Vec<Message>, budgeted: bool) -> ModelRequest {
        messages.extend(self.added.iter().cloned());
        ModelRequest {
            messages,
            current_turn_message_count: if budgeted { self.added.len() } else { 0 },
            context: self.request.context.clone(),
            tools: if self.tool_calls >= self.config.max_tool_calls {
                Vec::new()
            } else {
                self.tools.clone()
            },
        }
    }

    fn budgeted_request(&self, count: usize) -> ModelRequest {
        let turns = &self.history_turns[self.history_turns.len() - count..];
        let history = turns
            .iter()
            .flat_map(|range| self.request.history[range.clone()].iter())
            .cloned()
            .collect();
        self.model_request(history, true)
    }

    fn measure_context(&mut self, actions: &mut Vec<Action>, selection: Selection) {
        let request = self.budgeted_request(selection.count);
        let id = new_id();
        self.pending = Pending::Measure {
            id: id.clone(),
            selection,
        };
        actions.push(Action::MeasureContext {
            operation_id: id,
            request,
        });
    }

    fn generate(
        &mut self,
        actions: &mut Vec<Action>,
        request: ModelRequest,
        budget: Option<ContextBudgetReport>,
    ) {
        let id = new_id();
        self.pending = Pending::Model {
            id: id.clone(),
            started: Instant::now(),
        };
        self.draft.clear();
        self.model_calls += 1;
        self.context_report = budget;
        self.log(actions, "model.start", || {
            let mut details = json!({"step": self.model_calls, "request": request});
            if let Some(budget) = budget {
                details["contextBudget"] = json!(budget);
            }
            details
        });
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
        let user = Message::new(
            &request.turn_id,
            MessageContent::User {
                text: request.input.clone(),
            },
        );
        let tools = self.registry.allowed(&request.tool_names);
        let history_turns = if options.context_budget.is_some() {
            complete_turns(&request.history)
        } else {
            Vec::new()
        };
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
            history_turns,
            context_report: None,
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

    /// Report the token count for the exact candidate in `MeasureContext`.
    /// `Ok(None)` means the adapter could not fit the candidate in its input limit.
    pub fn context_measured(
        &mut self,
        operation_id: &str,
        result: Result<Option<u64>, Error>,
    ) -> Vec<Action> {
        let Some(turn) = &mut self.active else {
            return Vec::new();
        };
        let Pending::Measure { id, mut selection } = &turn.pending else {
            return Vec::new();
        };
        if id != operation_id {
            return Vec::new();
        }
        let Some(budget) = turn.options.context_budget else {
            return Vec::new();
        };
        let available = turn.history_turns.len();
        let mut actions = Vec::new();
        let (error, tokens) = match result {
            Ok(tokens) => match selection.measured(tokens, budget.input_limit(), available) {
                SelectionStep::MeasureAgain => {
                    turn.measure_context(&mut actions, selection);
                    return actions;
                }
                SelectionStep::Fit { count, tokens } => {
                    let request = turn.budgeted_request(count);
                    turn.generate(
                        &mut actions,
                        request,
                        Some(budget.report(available, count, Some(tokens))),
                    );
                    return actions;
                }
                SelectionStep::OverLimit => (
                    Error::new(
                        ErrorKind::ContextLimit,
                        "Current turn exceeds the model input budget",
                    ),
                    tokens,
                ),
            },
            Err(error) => (error, None),
        };
        turn.log(&mut actions, "context.error", || {
            json!({"contextBudget": budget.report(available, 0, tokens), "message": error.message})
        });
        actions.extend(self.finish(Err(error)));
        actions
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
        self.model_completed_with_usage(operation_id, reply, diagnostics, None)
    }

    pub fn model_completed_with_usage(
        &mut self,
        operation_id: &str,
        reply: Result<ModelReply, Error>,
        diagnostics: Option<Value>,
        actual_input_tokens: Option<u64>,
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
        if let (Some(report), Some(tokens)) = (&mut turn.context_report, actual_input_tokens) {
            report.input_tokens = Some(tokens);
        }
        let mut actions = Vec::new();
        turn.log(&mut actions, "model.end", || {
            let mut details = model_details(&reply, &turn.draft, *started, diagnostics);
            details["step"] = json!(turn.model_calls);
            if let Some(budget) = turn.context_report {
                details["contextBudget"] = json!(budget);
            }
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
            Pending::Measure { .. } => {},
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
        if request.current_turn_message_count > request.messages.len() {
            return Err(Error::new(
                ErrorKind::InvalidRequest,
                "Current-turn message count exceeds the model request length",
            ));
        }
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
                        final_context_budget: turn.context_report,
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
