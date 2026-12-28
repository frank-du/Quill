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
