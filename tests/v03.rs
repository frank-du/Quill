use quill::{
    mcp::{external_name, HttpRequest, McpServer, McpStore, McpTool},
    Action, Error, ErrorKind, HarnessConfig, MessageContent, ModelReply, ModelRequest, Runtime,
    Session, ToolCall, ToolDescriptor,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SERVER_ID: &str = "fixture";
fn definitions() -> Vec<McpTool> {
    vec![
        McpTool {
            name: "lookup".into(),
            description: Some("City lookup".into()),
            input_schema: json!({"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}),
        },
        McpTool {
            name: "forecast".into(),
            description: Some("Forecast".into()),
            input_schema: json!({"type":"object","properties":{"latitude":{"type":"number"}},"required":["latitude"]}),
        },
    ]
}
fn store(cached: bool) -> McpStore {
    McpStore::new(vec![McpServer {
        server_id: SERVER_ID.into(),
        name: "Weather".into(),
        endpoint: "https://example.com/mcp".into(),
        selected_tool_names: vec!["lookup".into(), "forecast".into()],
        cached_tool_definitions: cached.then(definitions),
    }])
    .unwrap()
}
fn local() -> ToolDescriptor {
    ToolDescriptor::new("status", "Device status", json!({"type":"object"}))
}
fn runtime(cached: bool) -> Runtime {
    Runtime::new(
        vec![local()],
        HarnessConfig {
            logging_enabled: true,
            ..Default::default()
        },
        store(cached),
    )
    .unwrap()
}
fn http(actions: &[Action]) -> HttpRequest {
    actions
        .iter()
        .find_map(|action| {
            if let Action::Http { request } = action {
                Some(request.clone())
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("no http action: {actions:?}"))
}
fn generate(actions: &[Action]) -> (String, ModelRequest) {
    actions
        .iter()
        .find_map(|action| {
            if let Action::Generate {
                operation_id,
                request,
            } = action
            {
                Some((operation_id.clone(), request.clone()))
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("no generation: {actions:?}"))
}
fn method(request: &HttpRequest) -> &str {
    request.body.as_ref().unwrap()["method"].as_str().unwrap()
}
fn respond(
    runtime: &mut Runtime,
    request: &HttpRequest,
    result: Value,
    headers: BTreeMap<String, String>,
) -> Vec<Action> {
    let mut headers = headers;
    headers.insert("Content-Type".into(), "application/json".into());
    assert!(runtime
        .http_head(&request.operation_id, 200, headers)
        .is_empty());
    let body = json!({"jsonrpc":"2.0","id":request.body.as_ref().unwrap()["id"],"result":result});
    assert!(runtime
        .http_data(&request.operation_id, &serde_json::to_vec(&body).unwrap())
        .is_empty());
    runtime.http_finished(&request.operation_id)
}
fn handshake(runtime: &mut Runtime, request: &HttpRequest) -> Vec<Action> {
    assert_eq!(method(request), "initialize");
    assert_eq!(
        request.body.as_ref().unwrap()["params"]["protocolVersion"],
        "2025-11-25"
    );
    assert!(!request.headers.contains_key("Mcp-Session-Id"));
    let initialized = respond(
        runtime,
        request,
        json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}),
        [("mCP-sEssion-iD".into(), "fixture-session".into())].into(),
    );
    let request = http(&initialized);
    assert_eq!(method(&request), "notifications/initialized");
    assert!(request.body.as_ref().unwrap().get("id").is_none());
    assert_eq!(request.headers["Mcp-Session-Id"], "fixture-session");
    assert_eq!(request.headers["MCP-Protocol-Version"], "2025-06-18");
    runtime.http_head(&request.operation_id, 202, Default::default())
}
fn model_call(id: &str, name: &str, arguments: Value) -> ModelReply {
    ModelReply::call(ToolCall {
        tool_call_id: id.into(),
        name: name.into(),
        arguments: arguments.as_object().unwrap().clone(),
    })
}
fn commit(session: &mut Session, actions: &[Action]) {
    let Action::TurnFinished {
        result: Some(result),
        error: None,
        ..
    } = actions.last().unwrap()
    else {
        panic!("no turn result: {actions:?}")
    };
    session.commit(result.clone()).unwrap();
}

#[test]
fn complete_discovery_and_remote_loop_then_cached_local_turn() {
    let mut runtime = runtime(false);
    let mut session = Session::new();
    let mut turn = session.begin("深圳天气").unwrap();
    turn.tool_names.push("status".into());
    let turn_id = turn.turn_id.clone();
    let start = runtime.start(turn).unwrap();
    let timer = start
        .iter()
        .find_map(|action| {
            if let Action::ScheduleTimeout {
                operation_id,
                timeout_ms: 5000,
            } = action
            {
                Some(operation_id.clone())
            } else {
                None
            }
        })
        .unwrap();
    let first = handshake(&mut runtime, &http(&start));
    let request = http(&first);
    assert_eq!(method(&request), "tools/list");
    let page = respond(
        &mut runtime,
        &request,
        json!({"tools":[definitions()[0]],"nextCursor":"next"}),
        Default::default(),
    );
    let request = http(&page);
    assert_eq!(request.body.as_ref().unwrap()["params"]["cursor"], "next");
    let ready = respond(
        &mut runtime,
        &request,
        json!({"tools":[definitions()[1]]}),
        Default::default(),
    );
    assert!(ready
        .iter()
        .any(|action| matches!(action,Action::CancelTimer{operation_id} if operation_id==&timer)));
    assert!(runtime.timeout(&timer).is_empty());
    let (id, request) = generate(&ready);
    let names: Vec<_> = request
        .tools
        .iter()
        .map(|tool| tool.name.as_str())
        .collect();
    let lookup = external_name(SERVER_ID, "lookup");
    let forecast = external_name(SERVER_ID, "forecast");
    assert_eq!(names, vec!["status", &lookup, &forecast]);
    let call = runtime.model_completed(
        &id,
        Ok(model_call("one", &lookup, json!({"name":"深圳"}))),
        None,
    );
    let request = http(&call);
    assert_eq!(method(&request), "tools/call");
    assert_eq!(request.body.as_ref().unwrap()["params"]["name"], "lookup");
    assert_eq!(
        request.body.as_ref().unwrap()["params"]["arguments"]["name"],
        "深圳"
    );
    assert!(call
        .iter()
        .all(|action| !matches!(action, Action::ExecuteTool { .. })));
    assert!(runtime
        .http_head(
            &request.operation_id,
            200,
            [(
                "Content-Type".into(),
                "text/event-stream; charset=utf-8".into()
            )]
            .into()
        )
        .is_empty());
    let rpc = json!({"jsonrpc":"2.0","id":request.body.as_ref().unwrap()["id"],"result":{"structuredContent":{"latitude":22.54},"content":[{"type":"text","text":"深圳"},{"type":"text","text":"{\"latitude\":22.54}"}]}});
    let event = format!(": ping\r\nevent: message\r\ndata: {}\r\n\r\n", rpc);
    let split = event.find('深').unwrap() + 1;
    assert!(runtime
        .http_data(&request.operation_id, &event.as_bytes()[..split])
        .is_empty());
    let next = runtime.http_data(&request.operation_id, &event.as_bytes()[split..]);
    assert!(next.iter().any(|action|matches!(action,Action::CancelOperation{operation_id} if operation_id==&request.operation_id)));
    assert!(next.iter().any(|action|matches!(action,Action::Log{event} if event.event=="mcp.response"&&event.turn_id.as_deref()==Some(&turn_id))));
    assert!(runtime.http_finished(&request.operation_id).is_empty());
    let (id, model) = generate(&next);
    assert!(
        matches!(&model.messages.last().unwrap().content,MessageContent::Tool{data,..} if data["content"]==json!(["深圳"])&&data["structuredContent"]["latitude"]==22.54)
    );
    let call = runtime.model_completed(
        &id,
        Ok(model_call("two", &forecast, json!({"latitude":22.54}))),
        None,
    );
    let request = http(&call);
    assert_eq!(request.body.as_ref().unwrap()["params"]["name"], "forecast");
    let next = respond(
        &mut runtime,
        &request,
        json!({"content":[{"type":"text","text":"多云"}],"isError":false}),
        Default::default(),
    );
    let (id, model) = generate(&next);
    assert!(
        matches!(&model.messages.last().unwrap().content,MessageContent::Tool{data,..} if data["content"]==json!(["多云"]))
    );
    let finished = runtime.model_completed(&id, Ok(ModelReply::answer("深圳多云")), None);
    let close = http(&finished);
    assert_eq!(close.method, "DELETE");
    assert_eq!(close.headers["Mcp-Session-Id"], "fixture-session");
    commit(&mut session, &finished);
    assert_eq!(session.history().len(), 6);
    let snapshot = serde_json::to_string(runtime.store()).unwrap();
    let cache: McpStore = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(
        cache.servers()[0]
            .cached_tool_definitions
            .as_ref()
            .unwrap()
            .len(),
        2
    );
    let mut turn = session.begin("device status").unwrap();
    turn.tool_names.push("status".into());
    let ready = runtime.start(turn).unwrap();
    assert!(!ready
        .iter()
        .any(|action| matches!(action, Action::Http { .. })));
    let (id, model) = generate(&ready);
    assert_eq!(model.messages.len(), 7);
    assert_eq!(model.tools.len(), 3);
    let actions = runtime.model_completed(&id, Ok(model_call("local", "status", json!({}))), None);
    let id = actions
        .iter()
        .find_map(|action| {
            if let Action::ExecuteTool { operation_id, .. } = action {
                Some(operation_id.clone())
            } else {
                None
            }
        })
        .unwrap();
    let (id, _) = generate(&runtime.tool_completed(
        &id,
        Ok(json!({"connected":true}).as_object().unwrap().clone()),
    ));
    commit(
        &mut session,
        &runtime.model_completed(&id, Ok(ModelReply::answer("connected")), None),
    );
    assert_eq!(session.history().len(), 10);
}

#[test]
fn cached_remote_connects_lazily_and_rpc_error_becomes_tool_data() {
    let mut runtime = runtime(true);
    let mut session = Session::new();
    let turn = session.begin("weather").unwrap();
    let ready = runtime
        .start_with_options(
            turn,
            quill::RunOptions {
                turn_events: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(!ready
        .iter()
        .any(|action| matches!(action, Action::Http { .. })));
    let (id, _) = generate(&ready);
    let actions = runtime.model_completed(
        &id,
        Ok(model_call(
            "one",
            &external_name(SERVER_ID, "lookup"),
            json!({"name":"test"}),
        )),
        None,
    );
    assert!(actions.iter().any(|action| matches!(action, Action::TurnEvent { event } if event.kind == quill::TurnEventKind::Started && event.tool_call_id == "one")));
    let after = handshake(&mut runtime, &http(&actions));
    let request = http(&after);
    assert!(runtime
        .http_head(
            &request.operation_id,
            200,
            [("Content-Type".into(), "application/json".into())].into()
        )
        .is_empty());
    let body = json!({"jsonrpc":"2.0","id":request.body.as_ref().unwrap()["id"],"error":{"code":-32603,"message":"server error"}});
    runtime.http_data(&request.operation_id, &serde_json::to_vec(&body).unwrap());
    let finished = runtime.http_finished(&request.operation_id);
    assert!(finished.iter().any(|action| matches!(action, Action::TurnEvent { event } if event.kind == quill::TurnEventKind::Failed && event.tool_call_id == "one")));
    let (id, model) = generate(&finished);
    assert!(
        matches!(&model.messages.last().unwrap().content,MessageContent::Tool{data,..} if data["isError"]==true&&data["message"]=="server error")
    );
    commit(
        &mut session,
        &runtime.model_completed(&id, Ok(ModelReply::answer("unavailable")), None),
    );
}

#[test]
fn discovery_timeout_falls_back_and_remote_cancel_ignores_stale_http() {
    let mut runtime = runtime(false);
    let mut session = Session::new();
    let mut turn = session.begin("offline").unwrap();
    turn.tool_names.push("status".into());
    let actions = runtime.start(turn).unwrap();
    let request = http(&actions);
    let timer = actions
        .iter()
        .find_map(|action| {
            if let Action::ScheduleTimeout { operation_id, .. } = action {
                Some(operation_id.clone())
            } else {
                None
            }
        })
        .unwrap();
    let next = runtime.timeout(&timer);
    let (id, model) = generate(&next);
    assert_eq!(model.tools.len(), 1);
    assert!(runtime
        .http_failed(&request.operation_id, Error::new(ErrorKind::Mcp, "late"))
        .is_empty());
    commit(
        &mut session,
        &runtime.model_completed(&id, Ok(ModelReply::answer("offline")), None),
    );
    runtime.replace_store(store(true)).unwrap();
    let turn = session.begin("cancel").unwrap();
    let turn_id = turn.turn_id.clone();
    let (id, _) = generate(&runtime.start(turn).unwrap());
    let actions = runtime.model_completed(
        &id,
        Ok(model_call(
            "one",
            &external_name(SERVER_ID, "lookup"),
            json!({"name":"test"}),
        )),
        None,
    );
    let request = http(&actions);
    let cancelled = runtime.cancel(&turn_id);
    assert!(cancelled.iter().any(|action|matches!(action,Action::CancelOperation{operation_id} if operation_id==&request.operation_id)));
    assert!(
        matches!(cancelled.last().unwrap(),Action::TurnFinished{error:Some(error),..} if error.kind==ErrorKind::Cancelled)
    );
    assert!(runtime
        .http_head(&request.operation_id, 202, Default::default())
        .is_empty());
    assert!(session.discard(&turn_id));
    assert!(!runtime.is_busy());
    assert_eq!(session.history().len(), 2);
}

#[test]
fn manual_discovery_selection_and_invalid_endpoint_and_cursor() {
    let mut runtime = runtime(false);
    assert!(runtime
        .store_mut()
        .unwrap()
        .add("invalid", "http://example.com")
        .is_err());
    let added = runtime
        .store_mut()
        .unwrap()
        .add("extra", "https://extra.example/mcp")
        .unwrap()
        .server_id
        .clone();
    runtime
        .store_mut()
        .unwrap()
        .select(&added, vec!["test".into(), "test".into()])
        .unwrap();
    let saved = serde_json::to_string(runtime.store()).unwrap();
    let restored: McpStore = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        restored.get(&added).unwrap().selected_tool_names,
        vec!["test"]
    );
    assert!(runtime.store_mut().unwrap().remove(&added));
    let (_, actions) = runtime.discover(SERVER_ID).unwrap();
    let actions = handshake(&mut runtime, &http(&actions));
    let request = http(&actions);
    let next = respond(
        &mut runtime,
        &request,
        json!({"tools":[definitions()[0]],"nextCursor":"loop"}),
        Default::default(),
    );
    let request = http(&next);
    let error = respond(
        &mut runtime,
        &request,
        json!({"tools":[],"nextCursor":"loop"}),
        Default::default(),
    );
    assert!(
        matches!(error.last().unwrap(),Action::McpDiscoveryFinished{error:Some(error),..} if error.kind==ErrorKind::Mcp)
    );
    assert!(runtime
        .store()
        .get(SERVER_ID)
        .unwrap()
        .cached_tool_definitions
        .is_none());
    assert!(!runtime.is_busy());
}

#[test]
fn cancel_during_handshake_does_not_reuse_uninitialized_session() {
    let mut runtime = runtime(false);
    let mut session = Session::new();
    let mut turn = session.begin("cancel discovery").unwrap();
    turn.tool_names.push("status".into());
    let turn_id = turn.turn_id.clone();
    let actions = runtime.start(turn).unwrap();
    let init = http(&actions);
    let notification = respond(
        &mut runtime,
        &init,
        json!({"protocolVersion":"2025-11-25"}),
        [("Mcp-Session-Id".into(), "old".into())].into(),
    );
    let pending = http(&notification);
    assert_eq!(method(&pending), "notifications/initialized");
    let cancelled = runtime.cancel(&turn_id);
    let delete = http(&cancelled);
    assert_eq!(delete.method, "DELETE");
    assert_eq!(delete.headers["Mcp-Session-Id"], "old");
    assert_eq!(delete.headers["MCP-Protocol-Version"], "2025-11-25");
    assert!(runtime
        .http_head(&pending.operation_id, 202, Default::default())
        .is_empty());
    assert!(session.discard(&turn_id));
    let actions = runtime.start(session.begin("next turn").unwrap()).unwrap();
    let init = http(&actions);
    assert_eq!(method(&init), "initialize");
    assert!(!init.headers.contains_key("Mcp-Session-Id"));
    assert!(!init.headers.contains_key("MCP-Protocol-Version"));
}

#[test]
fn discovery_can_be_refreshed_after_a_mismatched_rpc_response() {
    let mut runtime = runtime(false);
    let (_, start) = runtime.discover(SERVER_ID).unwrap();
    let init = http(&start);
    let request = http(&handshake(&mut runtime, &init));
    runtime.http_head(
        &request.operation_id,
        200,
        [("Content-Type".into(), "application/json".into())].into(),
    );
    runtime.http_data(
        &request.operation_id,
        &serde_json::to_vec(&json!({"jsonrpc":"2.0","id":999,"result":{"tools":[]}})).unwrap(),
    );
    let failed = runtime.http_finished(&request.operation_id);
    assert!(
        matches!(failed.last().unwrap(),Action::McpDiscoveryFinished{error:Some(error),..} if error.kind==ErrorKind::Mcp)
    );
    let (_, start) = runtime.discover(SERVER_ID).unwrap();
    let request = http(&handshake(&mut runtime, &http(&start)));
    let discovered = respond(
        &mut runtime,
        &request,
        json!({"tools":definitions()}),
        Default::default(),
    );
    assert!(
        matches!(discovered.last().unwrap(),Action::McpDiscoveryFinished{tools:Some(tools),error:None,..} if tools.len()==2)
    );
    assert_eq!(
        runtime
            .store()
            .get(SERVER_ID)
            .unwrap()
            .cached_tool_definitions
            .as_ref()
            .unwrap()
            .len(),
        2
    );
    assert!(!runtime.is_busy());
}
