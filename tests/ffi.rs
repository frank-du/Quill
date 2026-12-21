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
