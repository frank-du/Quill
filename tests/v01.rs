use quill::{
    Action, ErrorKind, Harness, MessageContent, ModelReply, Session, ToolCall, ToolDescriptor,
};
use serde_json::{json, Map, Value};

fn generate(actions: &[Action]) -> (&str, &quill::ModelRequest) {
    match actions.last().unwrap() {
        Action::Generate {
            operation_id,
            request,
        } => (operation_id, request),
        other => panic!("expected model request: {other:?}"),
    }
}

fn result(actions: &[Action]) -> quill::TurnResult {
    match actions.last().unwrap() {
        Action::TurnFinished {
            result: Some(result),
            error: None,
            ..
        } => result.clone(),
        other => panic!("expected result: {other:?}"),
    }
}

#[test]
fn streaming_and_session_history_round_trip() {
    let mut harness = Harness::new(vec![]).unwrap();
    let mut session = Session::new();
    let request = session.begin("hello").unwrap();
    let actions = harness.start(request.clone()).unwrap();
    let (id, request) = generate(&actions);
    assert_eq!(request.messages.len(), 1);
    assert!(
        matches!(harness.model_partial(id, "hel".into()).as_slice(), [Action::Partial { text, .. }] if text == "hel")
    );
    assert!(session.is_busy());
    let completed = result(&harness.model_completed(id, Ok(ModelReply::answer(" hello "))));
    assert_eq!(completed.answer, "hello");
    session.commit(completed).unwrap();
    let snapshot = serde_json::to_string(&session).unwrap();
    let mut restored: Session = serde_json::from_str(&snapshot).unwrap();
    let next = restored.begin("what did I say?").unwrap();
    let actions = harness.start(next).unwrap();
    assert_eq!(generate(&actions).1.messages.len(), 3);
    assert_eq!(restored.history().len(), 2);
}

#[test]
fn dispatch_and_cancel_reject_late_replies() {
    let descriptor = ToolDescriptor::strings(
        "route",
        "route lookup",
        [("name".into(), "route name".into())].into(),
    );
    let mut harness = Harness::new(vec![descriptor]).unwrap();
    let mut session = Session::new();
    let mut request = session.begin("route?").unwrap();
    request.tool_names = vec!["route".into()];
    let turn_id = request.turn_id.clone();
    let actions = harness.start(request).unwrap();
    let (id, _) = generate(&actions);
    let call = ToolCall {
        tool_call_id: "call1".into(),
        name: "route".into(),
        arguments: json!({"name":"hill"}).as_object().unwrap().clone(),
    };
    let actions = harness.model_completed(id, Ok(ModelReply::call(call)));
    let Action::ExecuteTool { operation_id, .. } = &actions[0] else {
        panic!("missing tool action")
    };
    let next = harness.tool_completed(
        operation_id,
        Ok(Map::from_iter([("minutes".into(), Value::from(25))])),
    );
    let (model_id, request) = generate(&next);
    assert!(
        matches!(&request.messages.last().unwrap().content, MessageContent::Tool { tool_call_id, .. } if tool_call_id == "call1")
    );
    let completed =
        result(&harness.model_completed(model_id, Ok(ModelReply::answer("25 minutes"))));
    assert_eq!(completed.new_messages.len(), 4);
    session.commit(completed).unwrap();
    let next = session.begin("cancel me").unwrap();
    let next_id = next.turn_id.clone();
    let actions = harness.start(next).unwrap();
    let (id, _) = generate(&actions);
    assert!(harness.cancel(&turn_id).is_empty());
    let cancelled = harness.cancel(&next_id);
    assert!(
        matches!(cancelled.last().unwrap(), Action::TurnFinished { error: Some(error), .. } if error.kind == ErrorKind::Cancelled)
    );
    assert!(harness
        .model_completed(id, Ok(ModelReply::answer("late")))
        .is_empty());
    assert!(session.discard(&next_id));
    assert_eq!(session.history().len(), 4);
    assert!(!harness.is_busy());
}

#[test]
fn restores_oc_v1_and_keeps_host_metadata() {
    let legacy = json!({"version":1,"sessionID":"old-session","history":[
        {"role":"user","id":"m1","text":"route?","guideTopic":"travel"},
        {"role":"tool_call","id":"m2","callId":"c1","name":"route","arguments":{}},
        {"role":"tool","id":"m3","callId":"c1","name":"route","data":{"minutes":25}},
        {"role":"assistant","id":"m4","text":"25 minutes"}
    ]});
    let session: Session = serde_json::from_value(legacy).unwrap();
    let snapshot = serde_json::to_value(&session).unwrap();
    assert_eq!(snapshot["version"], 2);
    assert_eq!(snapshot["sessionId"], "old-session");
    assert_eq!(snapshot["history"][0]["guideTopic"], "travel");
    assert_eq!(snapshot["history"][0]["messageId"], "m1");
    assert_eq!(snapshot["history"][1]["toolCallId"], "c1");
    assert_eq!(
        snapshot["history"][0]["turnId"],
        snapshot["history"][3]["turnId"]
    );
    assert!(snapshot["history"][1].get("callId").is_none());
    assert_eq!(
        serde_json::to_value(serde_json::from_value::<Session>(snapshot.clone()).unwrap()).unwrap(),
        snapshot
    );
}
