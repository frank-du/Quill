use quill::{
    Action, Error, ErrorKind, Harness, HarnessConfig, MessageContent, ModelReply, ModelRequest,
    Session, ToolCall, ToolDescriptor,
};
use serde_json::{json, Value};

fn tool() -> ToolDescriptor {
    ToolDescriptor::new(
        "lookup",
        "Find a value",
        json!({"type":"object","properties":{"key":{"type":"string"}},"required":["key"]}),
    )
}

fn call(id: &str, name: &str, args: Value) -> ModelReply {
    ModelReply::call(ToolCall {
        tool_call_id: id.into(),
        name: name.into(),
        arguments: args.as_object().unwrap().clone(),
    })
}

fn generation(actions: &[Action]) -> (&str, &ModelRequest) {
    actions
        .iter()
        .find_map(|action| match action {
            Action::Generate {
                operation_id,
                request,
            } => Some((operation_id.as_str(), request)),
            _ => None,
        })
        .expect("generate action")
}

fn dispatched(actions: &[Action]) -> &str {
    actions
        .iter()
        .find_map(|action| match action {
            Action::ExecuteTool { operation_id, .. } => Some(operation_id.as_str()),
            _ => None,
        })
        .expect("execute tool action")
}

fn assert_failure_pair(request: &ModelRequest, id: &str, code: &str) {
    let pair = &request.messages[request.messages.len() - 2..];
    assert!(
        matches!(&pair[0].content, MessageContent::ToolCall { tool_call_id, .. } if tool_call_id == id)
    );
    assert!(
        matches!(&pair[1].content, MessageContent::Tool { tool_call_id, data, .. }
        if tool_call_id == id && data["isError"] == true && data["error"]["code"] == code)
    );
}

#[test]
fn rejected_tool_calls_consume_budget_and_model_can_recover() {
    let mut harness = Harness::with_config(
        vec![tool()],
        HarnessConfig {
            max_tool_calls: 2,
            ..Default::default()
        },
    )
    .unwrap();
    let mut session = Session::new();
    let mut request = session.begin("Find something").unwrap();
    request.tool_names.push("lookup".into());
    let actions = harness.start(request).unwrap();
    let (id, _) = generation(&actions);
    let actions = harness.model_completed(id, Ok(call("bad-args", "lookup", json!({}))));
    assert!(actions
        .iter()
        .all(|action| !matches!(action, Action::ExecuteTool { .. })));
    let (id, request) = generation(&actions);
    assert_failure_pair(request, "bad-args", "invalid_arguments");

    let actions = harness.model_completed(id, Ok(call("missing", "other", json!({}))));
    assert!(actions
        .iter()
        .all(|action| !matches!(action, Action::ExecuteTool { .. })));
    let (id, request) = generation(&actions);
    assert_failure_pair(request, "missing", "tool_unavailable");
    assert!(request.tools.is_empty());
    assert_eq!(request.messages.len(), 5);
    let finished = harness.model_completed(id, Ok(ModelReply::answer("I could not look it up.")));
    let Some(Action::TurnFinished {
        result: Some(result),
        ..
    }) = finished.last()
    else {
        panic!("{finished:?}")
    };
    session.commit(result.clone()).unwrap();
    assert_eq!(session.history().len(), 6);
}

#[test]
fn dispatched_tool_errors_are_safe_to_show_and_terminal_errors_stop() {
    for (kind, code) in [
        (ErrorKind::Tool, "tool_failed"),
        (ErrorKind::InvalidResult, "invalid_tool_result"),
        (ErrorKind::Cancelled, ""),
        (ErrorKind::ToolTimeout, ""),
    ] {
        let mut harness = Harness::new(vec![tool()]).unwrap();
        let mut request = Session::new().begin("Find a key").unwrap();
        request.tool_names.push("lookup".into());
        let actions = harness.start(request).unwrap();
        let (id, _) = generation(&actions);
        let actions = harness.model_completed(id, Ok(call("find", "lookup", json!({"key":"A"}))));
        let id = dispatched(&actions);
        let actions = harness.tool_completed(id, Err(Error::new(kind, "internal details")));
        if code.is_empty() {
            assert!(
                matches!(actions.last(), Some(Action::TurnFinished {error:Some(error), result:None,..}) if error.kind == kind)
            );
            assert!(!harness.is_busy());
        } else {
            let (_, request) = generation(&actions);
            assert_failure_pair(request, "find", code);
            assert!(!serde_json::to_string(request)
                .unwrap()
                .contains("internal details"));
        }
        assert!(harness
            .tool_completed(id, Ok(Default::default()))
            .is_empty());
    }
}

#[test]
fn requested_tool_events_pair_start_and_outcome_without_logs() {
    use quill::{RunOptions, TurnEventKind};
    for outcome in [
        TurnEventKind::Succeeded,
        TurnEventKind::Failed,
        TurnEventKind::TimedOut,
        TurnEventKind::Cancelled,
    ] {
        let mut harness = Harness::new(vec![tool()]).unwrap();
        let mut request = Session::new().begin("Use a tool").unwrap();
        request.tool_names.push("lookup".into());
        let turn_id = request.turn_id.clone();
        let session_id = request.session_id.clone();
        let actions = harness
            .start_with_options(
                request,
                RunOptions {
                    turn_events: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let (id, _) = generation(&actions);
        let rejected = harness.model_completed(id, Ok(call("bad", "lookup", json!({}))));
        assert!(rejected
            .iter()
            .all(|action| !matches!(action, Action::TurnEvent { .. })));
        let (id, _) = generation(&rejected);
        let started =
            harness.model_completed(id, Ok(call("started", "lookup", json!({"key":"A"}))));
        let id = dispatched(&started);
        assert!(
            matches!(started.as_slice(), [Action::TurnEvent { event }, Action::ExecuteTool { .. }]
            if event.kind == TurnEventKind::Started && event.session_id == session_id && event.turn_id == turn_id
                && event.tool_call_id == "started" && event.tool_name == "lookup")
        );
        let finished = match outcome {
            TurnEventKind::Succeeded => harness.tool_completed(id, Ok(Default::default())),
            TurnEventKind::Failed => {
                harness.tool_completed(id, Err(Error::new(ErrorKind::Tool, "offline")))
            }
            TurnEventKind::TimedOut => harness.tool_timeout(id),
            TurnEventKind::Cancelled => harness.cancel(&turn_id),
            TurnEventKind::Started => unreachable!(),
        };
        let events: Vec<_> = finished
            .iter()
            .filter_map(|action| match action {
                Action::TurnEvent { event } => Some(event),
                Action::Log { .. } => panic!("logs were not enabled"),
                _ => None,
            })
            .collect();
        assert_eq!(events.len(), 1);
        let event = events[0];
        assert_eq!(event.kind, outcome);
        assert_eq!(event.session_id, session_id);
        assert_eq!(event.turn_id, turn_id);
        assert_eq!(event.tool_call_id, "started");
        assert_eq!(event.tool_name, "lookup");
        assert!(harness
            .tool_completed(id, Ok(Default::default()))
            .is_empty());
        assert!(harness.tool_timeout(id).is_empty());
    }
}

fn measurement(actions: &[Action]) -> (&str, &ModelRequest) {
    actions
        .iter()
        .find_map(|action| match action {
            Action::MeasureContext {
                operation_id,
                request,
            } => Some((operation_id.as_str(), request)),
            _ => None,
        })
        .expect("measure action")
}

fn respond_to_measurements(
    harness: &mut Harness,
    mut actions: Vec<Action>,
) -> (Vec<Action>, Vec<usize>) {
    let mut probes = Vec::new();
    while actions
        .iter()
        .any(|action| matches!(action, Action::MeasureContext { .. }))
    {
        let (id, request) = measurement(&actions);
        let history_len = request.messages.len() - request.current_turn_message_count;
        let history_turns = request.messages[..history_len]
            .iter()
            .filter(|message| matches!(message.content, MessageContent::User { .. }))
            .count();
        probes.push(history_turns);
        assert!(probes.len() < 8, "measurement did not converge");
        let tokens = request.current_turn_message_count as u64 * 20 + history_turns as u64 * 40;
        actions = harness.context_measured(id, Ok(Some(tokens)));
    }
    (actions, probes)
}

#[test]
fn context_budget_uses_whole_recent_turns_and_remeasures_after_tool_result() {
    use quill::{ContextBudget, Message, RunOptions, TurnContext};
    let mut messages = Vec::new();
    for index in 0..5 {
        messages.push(json!({"role":"user","text":format!("valid-{index}")}));
        messages.push(json!({"role":"assistant","text":"answer"}));
    }
    messages.extend([
        json!({"role":"user","text":"invalid-pair"}),
        json!({"role":"tool_call","name":"lookup","toolCallId":"unmatched","arguments":{}}),
        json!({"role":"tool","name":"lookup","toolCallId":"other","data":{}}),
        json!({"role":"assistant","text":"answer"}),
        json!({"role":"user","text":"recent"}),
        json!({"role":"tool_call","name":"lookup","toolCallId":"previous","arguments":{}}),
        json!({"role":"tool","name":"lookup","toolCallId":"previous","data":{"value":1}}),
        json!({"role":"assistant","text":"answer"}),
        json!({"role":"user","text":"incomplete"}),
    ]);
    let history: Vec<Message> = serde_json::from_value(Value::Array(messages)).unwrap();
    let mut session = Session::restore("session".into(), history);
    let original = session.history().to_vec();
    let mut request = session.begin("Find a key").unwrap();
    request.context = Some(TurnContext {
        instructions: "Help the user".into(),
        content: "Task context".into(),
        sources: vec![json!({"page":3})],
    });
    request.tool_names.push("lookup".into());
    let mut harness = Harness::with_config(
        vec![tool()],
        HarnessConfig {
            logging_enabled: true,
            ..Default::default()
        },
    )
    .unwrap();
    let actions = harness
        .start_with_options(
            request,
            RunOptions {
                context_budget: Some(ContextBudget {
                    context_tokens: 144,
                    reserved_output_tokens: 24,
                    uses_estimated_input: true,
                }),
                ..Default::default()
            },
        )
        .unwrap();
    let (measurement_id, request) = measurement(&actions);
    assert_eq!(request.messages.len(), 1);
    assert_eq!(request.context.as_ref().unwrap().sources[0]["page"], 3);
    assert!(harness
        .model_partial(measurement_id, "not a generation".into())
        .is_empty());
    assert!(harness
        .model_completed(measurement_id, Ok(ModelReply::answer("too early")))
        .is_empty());
    let (actions, probes) = respond_to_measurements(&mut harness, actions);
    assert_eq!(probes, vec![0, 1, 2, 4, 3]);
    let (id, request) = generation(&actions);
    assert_eq!(request.messages.len(), 7);
    assert_eq!(request.current_turn_message_count, 1);
    assert!(matches!(&request.messages[0].content,MessageContent::User {text} if text=="valid-4"));
    assert!(
        matches!(&request.messages[3].content,MessageContent::ToolCall {tool_call_id,..} if tool_call_id=="previous")
    );
    assert!(
        matches!(&request.messages[4].content,MessageContent::Tool {tool_call_id,..} if tool_call_id=="previous")
    );
    let actions = harness.model_completed(id, Ok(call("current", "lookup", json!({"key":"A"}))));
    let actions = harness.tool_completed(
        dispatched(&actions),
        Ok(json!({"value":2}).as_object().unwrap().clone()),
    );
    let (_, request) = measurement(&actions);
    assert_eq!(request.messages.len(), 3);
    assert_eq!(request.current_turn_message_count, 3);
    assert!(
        matches!(&request.messages[1].content,MessageContent::ToolCall {tool_call_id,..} if tool_call_id=="current")
    );
    assert!(
        matches!(&request.messages[2].content,MessageContent::Tool {tool_call_id,..} if tool_call_id=="current")
    );
    let (actions, probes) = respond_to_measurements(&mut harness, actions);
    assert_eq!(probes, vec![0, 1, 2]);
    let (id, request) = generation(&actions);
    assert_eq!(request.messages.len(), 7);
    assert_eq!(request.current_turn_message_count, 3);
    let snapshot = serde_json::to_value(request).unwrap();
    assert_eq!(snapshot["currentTurnMessageCount"], 3);
    assert!(actions.iter().any(|action| matches!(action, Action::Log{event} if event.event=="model.start" && event.details["contextBudget"]["estimatedInputTokens"]==100)));
    let actions =
        harness.model_completed_with_usage(id, Ok(ModelReply::answer("Found it")), None, Some(107));
    let Some(Action::TurnFinished {
        result: Some(result),
        ..
    }) = actions.last()
    else {
        panic!("{actions:?}")
    };
    let report = result.final_context_budget.unwrap();
    assert_eq!(report.history_turns_available, 6);
    assert_eq!(report.history_turns_retained, 1);
    assert_eq!(report.input_tokens, Some(107));
    assert_eq!(report.estimated_input_tokens, Some(100));
    assert!(actions.iter().any(|action| matches!(action, Action::Log{event} if event.event=="model.end" && event.details["contextBudget"]["inputTokens"]==107)));
    session.commit(result.clone()).unwrap();
    assert_eq!(&session.history()[..original.len()], original);
    assert_eq!(session.history().len(), original.len() + 4);
    let (_, actions) = harness
        .replay(serde_json::from_value(snapshot.clone()).unwrap())
        .unwrap();
    let (_, request) = generation(&actions);
    assert_eq!(serde_json::to_value(request).unwrap(), snapshot);
}

#[test]
fn context_limit_measurement_error_and_cancel_leave_no_pending_run() {
    use quill::{ContextBudget, RunOptions};
    let mut harness = Harness::new(vec![]).unwrap();
    let options = RunOptions {
        context_budget: Some(ContextBudget {
            context_tokens: 50,
            reserved_output_tokens: 10,
            uses_estimated_input: false,
        }),
        ..Default::default()
    };
    for (response, expected) in [
        (Ok(Some(41)), ErrorKind::ContextLimit),
        (Ok(None), ErrorKind::ContextLimit),
        (
            Err(Error::new(ErrorKind::Model, "measurement failed")),
            ErrorKind::Model,
        ),
    ] {
        let request = Session::new().begin("Measure").unwrap();
        let actions = harness
            .start_with_options(request, options.clone())
            .unwrap();
        let (id, _) = measurement(&actions);
        let result = harness.context_measured(id, response);
        assert!(
            matches!(result.last(),Some(Action::TurnFinished {result:None,error:Some(error),..}) if error.kind==expected)
        );
        assert!(!harness.is_busy());
    }
    let request = Session::new().begin("Cancel measurement").unwrap();
    let turn_id = request.turn_id.clone();
    let actions = harness
        .start_with_options(request, options.clone())
        .unwrap();
    let (id, _) = measurement(&actions);
    let result = harness.cancel(&turn_id);
    assert!(
        matches!(result.as_slice(), [Action::CancelOperation {operation_id}, Action::TurnFinished {error:Some(error),..}] if operation_id==id && error.kind==ErrorKind::Cancelled)
    );
    let actions = harness
        .start_with_options(Session::new().begin("Next").unwrap(), options)
        .unwrap();
    assert!(harness.context_measured(id, Ok(Some(10))).is_empty());
    let (id, _) = measurement(&actions);
    let actions = harness.context_measured(id, Ok(Some(40)));
    let (id, _) = generation(&actions);
    let finished = harness.model_completed(id, Ok(ModelReply::answer("Done")));
    assert!(
        matches!(finished.last(),Some(Action::TurnFinished{result:Some(result),..}) if result.final_context_budget.unwrap().input_tokens==Some(40))
    );
}
