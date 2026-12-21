use quill::{
    Action, Error, ErrorKind, Harness, HarnessConfig, MessageContent, ModelReply, ModelRequest,
    Session, ToolCall, ToolDescriptor,
};
use serde_json::{json, Value};

fn descriptor() -> ToolDescriptor {
    ToolDescriptor::new(
        "level",
        "set level",
        json!({
            "type":"object", "properties": {
                "level":{"type":"integer","minimum":0,"maximum":100},
                "enabled":{"type":"boolean"}, "notes":{"type":"array","items":{"type":"string"}},
                "detail":{"type":"object","properties":{"mode":{"type":"string","enum":["a","b"]}},"required":["mode"]}
            }, "required":["level"], "additionalProperties":false
        }),
    )
}

fn generate(actions: &[Action]) -> (String, ModelRequest) {
    actions
        .iter()
        .find_map(|action| match action {
            Action::Generate {
                operation_id,
                request,
            } => Some((operation_id.clone(), request.clone())),
            _ => None,
        })
        .unwrap()
}

fn tool(actions: &[Action]) -> String {
    actions
        .iter()
        .find_map(|action| match action {
            Action::ExecuteTool { operation_id, .. } => Some(operation_id.clone()),
            _ => None,
        })
        .unwrap()
}

fn reply(id: &str, level: i32) -> ModelReply {
    ModelReply::call(ToolCall {
        tool_call_id: id.into(),
        name: "level".into(),
        arguments: json!({"level":level}).as_object().unwrap().clone(),
    })
}

fn error(actions: &[Action]) -> ErrorKind {
    match actions.last().unwrap() {
        Action::TurnFinished {
            error: Some(error),
            result: None,
            ..
        } => error.kind,
        other => panic!("missing error: {other:?}"),
    }
}

#[test]
fn typed_schema_matches_oc_subset() {
    let tool = descriptor();
    for valid in [
        json!({"level":0}),
        json!({"level":60.0,"enabled":true,"notes":["a"],"detail":{"mode":"b"}}),
    ] {
        assert!(
            tool.accepts_arguments(valid.as_object().unwrap()),
            "{valid}"
        );
    }
    for invalid in [
        json!({}),
        json!({"level":true}),
        json!({"level":60.5}),
        json!({"level":101}),
        json!({"level":-1}),
        json!({"level":2,"enabled":1}),
        json!({"level":60,"notes":[1]}),
        json!({"level":60,"detail":{"mode":"c"}}),
        json!({"level":60,"other":1}),
    ] {
        assert!(
            !tool.accepts_arguments(invalid.as_object().unwrap()),
            "{invalid}"
        );
    }
    let tool = ToolDescriptor::new(
        "nullable",
        "nullable",
        json!({"type":"object", "additionalProperties":{"type":"null"}}),
    );
    assert!(tool.accepts_arguments(json!({"a":null}).as_object().unwrap()));
    assert!(!tool.accepts_arguments(json!({"a":false}).as_object().unwrap()));
}

#[test]
fn sequential_budget_logs_and_model_only_replay() {
    let mut harness = Harness::with_config(
        vec![descriptor()],
        HarnessConfig {
            max_tool_calls: 2,
            logging_enabled: true,
            ..Default::default()
        },
    )
    .unwrap();
    let mut session = Session::new();
    let mut request = session.begin("two steps").unwrap();
    request.tool_names = vec!["level".into()];
    let turn_id = request.turn_id.clone();
    let mut all = harness.start(request).unwrap();
    assert_eq!(
        harness.replace_tools(vec![]).unwrap_err().kind,
        ErrorKind::Busy
    );
    let (id, snapshot) = generate(&all);
    let serialized = serde_json::to_string(&snapshot).unwrap();
    let decoded: ModelRequest = serde_json::from_str(&serialized).unwrap();
    assert_eq!(snapshot, decoded);
    let step = harness.model_completed(&id, Ok(reply("a", 20)));
    let id = tool(&step);
    all.extend(step);
    let step = harness.tool_completed(&id, Ok(json!({"level":20}).as_object().unwrap().clone()));
    let (id, request) = generate(&step);
    assert_eq!(request.tools.len(), 1);
    assert!(
        matches!(&request.messages.last().unwrap().content,MessageContent::Tool {data,..} if data["level"] == 20)
    );
    all.extend(step);
    let step = harness.model_completed(&id, Ok(reply("b", 60)));
    let id = tool(&step);
    all.extend(step);
    let step = harness.tool_completed(&id, Ok(json!({"level":60}).as_object().unwrap().clone()));
    let (id, request) = generate(&step);
    assert!(request.tools.is_empty());
    assert!(
        matches!(&request.messages.last().unwrap().content,MessageContent::Tool {data,..} if data["level"] == 60)
    );
    all.extend(step);
    let step = harness.model_completed_with_diagnostics(
        &id,
        Ok(ModelReply::answer("done")),
        Some(json!({"outputTokens":2})),
    );
    match step.last().unwrap() {
        Action::TurnFinished {
            result: Some(result),
            ..
        } => {
            assert_eq!(result.new_messages.len(), 6);
            session.commit(result.clone()).unwrap();
        }
        other => panic!("{other:?}"),
    }
    all.extend(step);
    let logs: Vec<_> = all
        .iter()
        .filter_map(|action| {
            if let Action::Log { event } = action {
                Some(event)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(logs.first().unwrap().event, "turn.start");
    assert_eq!(logs.last().unwrap().details["modelCalls"], 3);
    assert_eq!(logs.last().unwrap().details["toolCalls"], 2);
    assert!(logs
        .iter()
        .all(|event| event.turn_id.as_deref() == Some(&turn_id)
            && event.session_id.as_deref() == Some(session.id())));
    assert!(logs
        .iter()
        .any(|event| event.details["diagnostics"]["outputTokens"] == 2));
    let (replay_id, actions) = harness.replay(decoded).unwrap();
    let (id, _) = generate(&actions);
    let replayed = harness.model_completed(&id, Ok(reply("replay", 80)));
    assert!(
        matches!(replayed.last().unwrap(),Action::ReplayFinished {replay_id:id,reply:Some(_),error:None} if id==&replay_id)
    );
    assert!(replayed
        .iter()
        .all(|action| !matches!(action, Action::ExecuteTool { .. })));
    assert_eq!(session.history().len(), 6);
}

#[test]
fn timeout_rejection_and_stale_callbacks_leave_session_clean() {
    let mut harness = Harness::with_config(
        vec![descriptor()],
        HarnessConfig {
            max_tool_calls: 2,
            tool_timeout_ms: 25,
            ..Default::default()
        },
    )
    .unwrap();
    let mut session = Session::new();
    let mut request = session.begin("timeout").unwrap();
    request.tool_names.push("level".into());
    let turn_id = request.turn_id.clone();
    let (id, _) = generate(&harness.start(request).unwrap());
    let tool_id = tool(&harness.model_completed(&id, Ok(reply("a", 10))));
    let timeout = harness.tool_timeout(&tool_id);
    assert_eq!(error(&timeout), ErrorKind::ToolTimeout);
    assert!(matches!(&timeout[0],Action::CancelOperation{operation_id} if operation_id==&tool_id));
    assert!(harness
        .tool_completed(&tool_id, Ok(Default::default()))
        .is_empty());
    assert!(session.discard(&turn_id));
    let mut request = session.begin("repeat").unwrap();
    request.tool_names.push("level".into());
    let turn_id = request.turn_id.clone();
    let (id, _) = generate(&harness.start(request).unwrap());
    let new_tool = tool(&harness.model_completed(&id, Ok(reply("same", 10))));
    assert!(harness.tool_timeout(&tool_id).is_empty());
    let (id, _) = generate(&harness.tool_completed(&new_tool, Ok(Default::default())));
    assert_eq!(
        error(&harness.model_completed(&id, Ok(reply("same", 20)))),
        ErrorKind::InvalidArguments
    );
    assert!(session.discard(&turn_id));
    assert!(session.history().is_empty());
    let mut request = session.begin("model fails").unwrap();
    request.tool_names.push("level".into());
    let (id, _) = generate(&harness.start(request).unwrap());
    assert_eq!(
        error(&harness.model_completed(&id, Err(Error::new(ErrorKind::Model, "offline")))),
        ErrorKind::Model
    );
    assert!(!harness.is_busy());
    assert!(session.history().is_empty());
}

#[test]
fn zero_budget_and_invalid_registry() {
    let mut harness = Harness::with_config(
        vec![descriptor()],
        HarnessConfig {
            max_tool_calls: 0,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(harness
        .replace_tools(vec![descriptor(), descriptor()])
        .is_err());
    let mut request = Session::new().begin("call").unwrap();
    request.tool_names.push("level".into());
    let (id, model) = generate(&harness.start(request).unwrap());
    assert!(model.tools.is_empty());
    assert_eq!(
        error(&harness.model_completed(&id, Ok(reply("a", 10)))),
        ErrorKind::ToolLimit
    );
    assert!(matches!(
        serde_json::to_value(harness.config()).unwrap()["maxToolCalls"],
        Value::Number(_)
    ));
}
