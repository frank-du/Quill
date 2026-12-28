use quill::ffi::{
    quill_buffer_free, quill_create, quill_destroy, quill_execute, quill_http_data, QuillHandle,
};
use serde_json::{json, Value};

fn command(handle: *mut QuillHandle, command: Value) -> Value {
    let bytes = serde_json::to_vec(&command).unwrap();
    unsafe {
        let result = quill_execute(handle, bytes.as_ptr(), bytes.len());
        let response =
            serde_json::from_slice(std::slice::from_raw_parts(result.data, result.len)).unwrap();
        quill_buffer_free(result);
        response
    }
}

#[test]
fn c_abi_session_transaction_and_invalid_commands() {
    let handle = quill_create();
    assert!(!handle.is_null());
    let invalid = command(handle, json!({"type":"unknown"}));
    assert_eq!(invalid["ok"], false);
    let request = command(handle, json!({"type":"session_begin","input":"hello"}))["data"].clone();
    let run = command(handle, json!({"type":"start","request":request}));
    assert_eq!(run["ok"], true);
    let id = run["actions"][0]["operationId"].clone();
    assert_eq!(
        command(handle, json!({"type":"model_completed","operationId":id}))["ok"],
        false
    );
    // A malformed completion must not clear the active operation.
    let result = command(
        handle,
        json!({"type":"model_completed","operationId":id,"reply":{"text":"hello"}}),
    );
    let completed = result["actions"][0]["result"].clone();
    assert_eq!(completed["answer"], "hello");
    assert_eq!(
        command(handle, json!({"type":"session_snapshot"}))["data"]["history"],
        json!([])
    );
    let committed = command(handle, json!({"type":"session_commit","result":completed}));
    assert_eq!(committed["data"]["history"].as_array().unwrap().len(), 2);
    assert_eq!(
        command(handle, json!({"type":"session_commit","result":completed}))["ok"],
        false
    );
    assert_eq!(
        command(
            handle,
            json!({"type":"model_completed","operationId":id,"reply":{"text":"late"}})
        )["actions"],
        json!([])
    );
    // Raw data for a stale HTTP ID is ignored and the returned buffer is owned by Quill.
    unsafe {
        let stale = b"stale";
        let data = [0xff];
        let result = quill_http_data(
            handle,
            stale.as_ptr(),
            stale.len(),
            data.as_ptr(),
            data.len(),
        );
        let reply: Value =
            serde_json::from_slice(std::slice::from_raw_parts(result.data, result.len)).unwrap();
        quill_buffer_free(result);
        assert_eq!(reply["actions"], json!([]));
        quill_destroy(handle);
    }
}

#[test]
fn v04_opt_in_actions_and_malformed_tool_result() {
    let handle = quill_create();
    assert!(!handle.is_null());
    assert_eq!(
        command(
            handle,
            json!({"type":"replace_tools","tools":[{"name":"lookup","description":"Find a value","parameters":{"type":"object"}}]})
        )["ok"],
        true
    );
    for enabled in [false, true] {
        let request = json!({"sessionId":"session","turnId":"turn","input":"Find a value","history":[],"toolNames":["lookup"]});
        let start = if enabled {
            json!({"type":"start","request":request,"options":{"turnEvents":true}})
        } else {
            json!({"type":"start","request":request})
        };
        let actions = command(handle, start);
        let id = &actions["actions"][0]["operationId"];
        let actions = command(
            handle,
            json!({"type":"model_completed","operationId":id,"reply":{"text":"","toolCall":{"toolCallId":"lookup-1","name":"lookup","arguments":{}}}}),
        );
        let steps = actions["actions"].as_array().unwrap();
        assert_eq!(steps.len(), if enabled { 2 } else { 1 });
        if enabled {
            assert_eq!(
                steps[0]["event"],
                json!({"kind":"tool_started","sessionId":"session","turnId":"turn","toolCallId":"lookup-1","toolName":"lookup"})
            );
        }
        let id = &steps.last().unwrap()["operationId"];
        let actions = command(
            handle,
            json!({"type":"tool_completed","operationId":id,"data":null}),
        );
        let steps = actions["actions"].as_array().unwrap();
        assert_eq!(steps.len(), if enabled { 2 } else { 1 });
        if enabled {
            assert_eq!(steps[0]["event"]["kind"], "tool_failed");
        }
        let generate = steps.last().unwrap();
        assert_eq!(
            generate["request"]["messages"][2]["data"]["error"]["code"],
            "invalid_tool_result"
        );
        let id = &generate["operationId"];
        assert_eq!(
            command(
                handle,
                json!({"type":"model_completed","operationId":id,"reply":{"text":"done"}})
            )["actions"][0]["type"],
            "turn_finished"
        );
    }
    unsafe {
        quill_destroy(handle);
    }
}

#[test]
fn v04_c_abi_context_measurement_reports_actual_input_tokens() {
    let handle = quill_create();
    assert!(!handle.is_null());
    let request =
        json!({"sessionId":"session","turnId":"turn","input":"Hello","history":[],"toolNames":[]});
    let invalid = command(
        handle,
        json!({"type":"start","request":request,"options":{"contextBudget":{"contextTokens":10,"reservedOutputTokens":10}}}),
    );
    assert_eq!(invalid["error"]["kind"], "invalid_request");
    let start = command(
        handle,
        json!({"type":"start","request":request,"options":{"contextBudget":{"contextTokens":96,"reservedOutputTokens":16,"usesEstimatedInput":true}}}),
    );
    let measure = &start["actions"][0];
    assert_eq!(measure["type"], "measure_context");
    assert_eq!(measure["request"]["currentTurnMessageCount"], 1);
    let id = &measure["operationId"];
    let ambiguous = command(
        handle,
        json!({"type":"context_measured","operationId":id,"inputTokens":29,"exceedsLimit":true}),
    );
    assert_eq!(ambiguous["ok"], false);
    let steps = command(
        handle,
        json!({"type":"context_measured","operationId":id,"inputTokens":29}),
    );
    let generate = &steps["actions"][0];
    assert_eq!(generate["type"], "generate");
    assert_eq!(generate["request"], measure["request"]);
    let steps = command(
        handle,
        json!({"type":"model_completed","operationId":generate["operationId"],"reply":{"text":"Hello"},"actualInputTokens":31}),
    );
    assert_eq!(
        steps["actions"][0]["result"]["finalContextBudget"],
        json!({
            "contextTokens":96,"reservedOutputTokens":16,"historyTurnsAvailable":0,"historyTurnsRetained":0,
            "inputTokens":31,"estimatedInputTokens":29
        })
    );
    unsafe {
        quill_destroy(handle);
    }
}

#[test]
fn oc_v2_snapshots_can_switch_sessions_with_host_budget_sidecar() {
    const A: &str = "32C51FD3-BC6F-4587-8811-68D5131E43B3";
    const B: &str = "23142898-BB95-4B13-A23F-F8BA5075DCA4";
    const TURN: &str = "21112CA8-9D38-4552-8D22-BCCF3D80C4A2";
    let handle = quill_create();
    assert!(!handle.is_null());
    // NavLink stores runtime budget details alongside, keyed by turn ID. The
    // host retains this alongside the history it submits to Quill.
    let mut oc_a = json!({"version":2,"sessionId":A,"history":[
        {"messageId":"m1","turnId":TURN,"role":"user","text":"Weather?"},
        {"messageId":"m2","turnId":TURN,"role":"tool_call","toolCallId":"t1","name":"weather","arguments":{"city":"test"}},
        {"messageId":"m3","turnId":TURN,"role":"tool","toolCallId":"t1","name":"weather","data":{"forecast":"clear"}},
        {"messageId":"m4","turnId":TURN,"role":"assistant","text":"Clear"}
    ],"contextBudgets":{(TURN):{"contextTokens":4096,"reservedOutputTokens":512,"inputTokens":68,"historyTurnsRetained":0,"historyTurnsAvailable":0}}});
    let budget_file_data = oc_a
        .as_object_mut()
        .unwrap()
        .remove("contextBudgets")
        .unwrap();
    let result = command(handle, json!({"type":"session_restore","snapshot":oc_a}));
    assert_eq!(result["data"], oc_a);
    let abandoned =
        command(handle, json!({"type":"session_begin","input":"Follow up"}))["data"].clone();
    assert_eq!(abandoned["history"], oc_a["history"]);
    assert_eq!(
        command(
            handle,
            json!({"type":"session_discard","turnId":abandoned["turnId"]})
        )["data"],
        true
    );
    let other = json!({"version":2,"sessionId":B,"history":[]});
    assert_eq!(
        command(handle, json!({"type":"session_restore","snapshot":other}))["data"],
        other
    );
    let request = command(
        handle,
        json!({"type":"session_begin","input":"Different session"}),
    )["data"]
        .clone();
    let start = command(handle, json!({"type":"start","request":request}));
    assert!(start["actions"][0]["request"]["messages"]
        .as_array()
        .is_some_and(|msgs| msgs.len() == 1));
    let result = command(
        handle,
        json!({"type":"model_completed","operationId":start["actions"][0]["operationId"],"reply":{"text":"New answer"}}),
    );
    let committed = command(
        handle,
        json!({"type":"session_commit","result":result["actions"][0]["result"]}),
    );
    assert_eq!(committed["data"]["sessionId"], B);
    assert_eq!(committed["data"]["history"].as_array().unwrap().len(), 2);
    let restored = command(handle, json!({"type":"session_restore","snapshot":oc_a}));
    let mut saved_again = restored["data"].clone();
    saved_again["contextBudgets"] = budget_file_data.clone();
    assert_eq!(saved_again["history"], oc_a["history"]);
    assert_eq!(saved_again["contextBudgets"][TURN]["inputTokens"], 68);
    assert_eq!(saved_again["sessionId"], A);
    unsafe {
        quill_destroy(handle);
    }
}
