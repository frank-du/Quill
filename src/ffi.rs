//! C ABI for native hosts. See `include/quill.h` for the lifetime and threading
//! contract. No Rust references or Rust-allocated strings cross the boundary.
use crate::{
    mcp::McpStore, Action, Error, ErrorKind, HarnessConfig, ModelReply, ModelRequest, RunOptions,
    Runtime, Session, ToolDescriptor, TurnRequest, TurnResult,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    ffi::c_char,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr, slice,
};

#[repr(C)]
pub struct QuillBuffer {
    pub data: *mut u8,
    pub len: usize,
}

impl QuillBuffer {
    fn from_reply(reply: Reply) -> Self {
        let bytes = serde_json::to_vec(&reply).unwrap_or_else(|_| br#"{"ok":false,"actions":[],"error":{"kind":"invalid_result","message":"Unable to encode response"}}"#.to_vec()).into_boxed_slice();
        let len = bytes.len();
        Self {
            data: Box::into_raw(bytes).cast::<u8>(),
            len,
        }
    }
}

/// Opaque to C. All calls for the same handle must be serialized by the host.
pub struct QuillHandle {
    runtime: Runtime,
    session: Session,
    poisoned: bool,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum Command {
    Status,
    Configure {
        config: HarnessConfig,
    },
    ReplaceTools {
        tools: Vec<ToolDescriptor>,
    },
    Start {
        request: TurnRequest,
        #[serde(default)]
        options: RunOptions,
    },
    ModelPartial {
        operation_id: String,
        text: String,
    },
    ModelCompleted {
        operation_id: String,
        reply: Option<Value>,
        error: Option<Error>,
        diagnostics: Option<Value>,
        actual_input_tokens: Option<u64>,
    },
    ContextMeasured {
        operation_id: String,
        input_tokens: Option<u64>,
        #[serde(default)]
        exceeds_limit: bool,
        error: Option<Error>,
    },
    ToolCompleted {
        operation_id: String,
        #[serde(default, deserialize_with = "present_json")]
        data: Option<Value>,
        error: Option<Error>,
    },
    Cancel {
        run_id: String,
    },
    Timeout {
        operation_id: String,
    },
    Replay {
        request: ModelRequest,
    },
    SessionSnapshot,
    SessionNew,
    SessionRestore {
        snapshot: Session,
    },
    SessionBegin {
        input: String,
    },
    SessionCommit {
        result: TurnResult,
    },
    SessionDiscard {
        turn_id: String,
    },
    McpStore,
    McpRestore {
        servers: McpStore,
    },
    McpAdd {
        name: String,
        endpoint: String,
    },
    McpRemove {
        server_id: String,
    },
    McpSelect {
        server_id: String,
        tool_names: Vec<String>,
    },
    McpDiscover {
        server_id: String,
    },
    HttpHead {
        operation_id: String,
        status: u16,
        headers: BTreeMap<String, String>,
    },
    HttpData {
        operation_id: String,
        data: Vec<u8>,
    },
    HttpFinished {
        operation_id: String,
    },
    HttpFailed {
        operation_id: String,
        error: Error,
    },
}

#[derive(Serialize)]
struct Reply {
    ok: bool,
    actions: Vec<Action>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Error>,
}

impl Reply {
    fn actions(actions: Vec<Action>) -> Self {
        Self {
            ok: true,
            actions,
            data: None,
            error: None,
        }
    }
    fn data(data: Value) -> Self {
        Self {
            ok: true,
            actions: Vec::new(),
            data: Some(data),
            error: None,
        }
    }
    fn run(id: String, actions: Vec<Action>) -> Self {
        Self {
            ok: true,
            actions,
            data: Some(json!({"runId":id})),
            error: None,
        }
    }
    fn error(error: Error) -> Self {
        Self {
            ok: false,
            actions: Vec::new(),
            data: None,
            error: Some(error),
        }
    }
}

impl QuillHandle {
    fn idle(&self) -> Result<(), Error> {
        if self.runtime.is_busy() {
            return Err(Error::new(ErrorKind::Busy, "Runtime is busy"));
        }
        Ok(())
    }

    fn execute(&mut self, command: Command) -> Result<Reply, Error> {
        let reply = match command {
            Command::Status => Reply::data(
                json!({"busy":self.runtime.is_busy(),"sessionBusy":self.session.is_busy(),"config":self.runtime.config()}),
            ),
            Command::Configure { config } => {
                self.runtime.configure(config)?;
                Reply::actions(Vec::new())
            }
            Command::ReplaceTools { tools } => {
                self.runtime.replace_tools(tools)?;
                Reply::actions(Vec::new())
            }
            Command::Start { request, options } => {
                Reply::actions(self.runtime.start_with_options(request, options)?)
            }
            Command::ModelPartial { operation_id, text } => {
                Reply::actions(self.runtime.model_partial(&operation_id, text))
            }
            Command::ModelCompleted {
                operation_id,
                reply,
                error,
                diagnostics,
                actual_input_tokens,
            } => {
                let result = completion(reply, error)?.and_then(|reply| {
                    serde_json::from_value::<ModelReply>(reply).map_err(|_| {
                        Error::new(ErrorKind::InvalidResult, "Model returned an invalid reply")
                    })
                });
                Reply::actions(self.runtime.model_completed_with_usage(
                    &operation_id,
                    result,
                    diagnostics,
                    actual_input_tokens,
                ))
            }
            Command::ContextMeasured {
                operation_id,
                input_tokens,
                exceeds_limit,
                error,
            } => {
                let result = match (input_tokens, exceeds_limit, error) {
                    (Some(tokens), false, None) => Ok(Some(tokens)),
                    (None, true, None) => Ok(None),
                    (None, false, Some(error)) => Err(error),
                    _ => {
                        return Err(invalid(
                            "Context measurement requires inputTokens, exceedsLimit, or error",
                        ))
                    }
                };
                Reply::actions(self.runtime.context_measured(&operation_id, result))
            }
            Command::ToolCompleted {
                operation_id,
                data,
                error,
            } => {
                // Some hosts serialize an absent result as null on the error path.
                let data = data.filter(|value| !value.is_null() || error.is_none());
                let result = completion(data, error)?.and_then(|value| match value {
                    Value::Object(data) => Ok(data),
                    _ => Err(Error::new(
                        ErrorKind::InvalidResult,
                        "Expected a tool result object",
                    )),
                });
                Reply::actions(self.runtime.tool_completed(&operation_id, result))
            }
            Command::Cancel { run_id } => Reply::actions(self.runtime.cancel(&run_id)),
            Command::Timeout { operation_id } => {
                Reply::actions(self.runtime.timeout(&operation_id))
            }
            Command::Replay { request } => {
                let (id, actions) = self.runtime.replay(request)?;
                Reply::run(id, actions)
            }
            Command::SessionSnapshot => Reply::data(json!(self.session)),
            Command::SessionNew => {
                self.idle()?;
                if self.session.is_busy() {
                    return Err(Error::new(ErrorKind::Busy, "Session has a pending turn"));
                }
                self.session = Session::new();
                Reply::data(json!(self.session))
            }
            Command::SessionRestore { snapshot } => {
                self.idle()?;
                if self.session.is_busy() {
                    return Err(Error::new(ErrorKind::Busy, "Session has a pending turn"));
                }
                self.session = snapshot;
                Reply::data(json!(self.session))
            }
            Command::SessionBegin { input } => {
                self.idle()?;
                Reply::data(json!(self.session.begin(input)?))
            }
            Command::SessionCommit { result } => {
                self.idle()?;
                self.session.commit(result)?;
                Reply::data(json!(self.session))
            }
            Command::SessionDiscard { turn_id } => {
                self.idle()?;
                Reply::data(json!(self.session.discard(&turn_id)))
            }
            Command::McpStore => Reply::data(json!(self.runtime.store())),
            Command::McpRestore { servers } => {
                self.runtime.replace_store(servers)?;
                Reply::data(json!(self.runtime.store()))
            }
            Command::McpAdd { name, endpoint } => {
                Reply::data(json!(self.runtime.store_mut()?.add(&name, &endpoint)?))
            }
            Command::McpRemove { server_id } => {
                Reply::data(json!(self.runtime.store_mut()?.remove(&server_id)))
            }
            Command::McpSelect {
                server_id,
                tool_names,
            } => {
                self.runtime.store_mut()?.select(&server_id, tool_names)?;
                Reply::data(json!(self.runtime.store()))
            }
            Command::McpDiscover { server_id } => {
                let (id, actions) = self.runtime.discover(&server_id)?;
                Reply::run(id, actions)
            }
            Command::HttpHead {
                operation_id,
                status,
                headers,
            } => Reply::actions(self.runtime.http_head(&operation_id, status, headers)),
            Command::HttpData { operation_id, data } => {
                Reply::actions(self.runtime.http_data(&operation_id, &data))
            }
            Command::HttpFinished { operation_id } => {
                Reply::actions(self.runtime.http_finished(&operation_id))
            }
            Command::HttpFailed {
                operation_id,
                error,
            } => Reply::actions(self.runtime.http_failed(&operation_id, error)),
        };
        Ok(reply)
    }
}

fn present_json<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

fn completion<T>(value: Option<T>, error: Option<Error>) -> Result<Result<T, Error>, Error> {
    match (value, error) {
        (Some(value), None) => Ok(Ok(value)),
        (None, Some(error)) => Ok(Err(error)),
        _ => Err(Error::new(
            ErrorKind::InvalidRequest,
            "Completion requires exactly one of result or error",
        )),
    }
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidRequest, message)
}

/// Create an empty runtime with default configuration and a fresh session.
#[no_mangle]
pub extern "C" fn quill_create() -> *mut QuillHandle {
    catch_unwind(|| {
        Runtime::new(Vec::new(), HarnessConfig::default(), McpStore::default())
            .map(|runtime| {
                Box::into_raw(Box::new(QuillHandle {
                    runtime,
                    session: Session::new(),
                    poisoned: false,
                }))
            })
            .unwrap_or(ptr::null_mut())
    })
    .unwrap_or(ptr::null_mut())
}

/// The static version string is valid for the life of the process.
#[no_mangle]
pub extern "C" fn quill_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast()
}

/// Destroy a handle after the host has stopped its outstanding callbacks.
///
/// # Safety
/// `handle` must be null or a live pointer returned by `quill_create`. It must
/// be used exclusively for this call and must never be used after destruction.
#[no_mangle]
pub unsafe extern "C" fn quill_destroy(handle: *mut QuillHandle) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) });
    }
}

fn perform(
    handle: *mut QuillHandle,
    operation: impl FnOnce(&mut QuillHandle) -> Result<Reply, Error>,
) -> QuillBuffer {
    if handle.is_null() {
        return QuillBuffer::from_reply(Reply::error(invalid("Null Quill handle")));
    }
    // The C caller serializes every operation on a valid, live handle.
    let handle = unsafe { &mut *handle };
    if handle.poisoned {
        return QuillBuffer::from_reply(Reply::error(Error::new(
            ErrorKind::InvalidResult,
            "Quill handle is unusable after an internal failure",
        )));
    }
    let reply = match catch_unwind(AssertUnwindSafe(|| operation(handle))) {
        Ok(Ok(reply)) => reply,
        Ok(Err(error)) => Reply::error(error),
        Err(_) => {
            handle.poisoned = true;
            Reply::error(Error::new(
                ErrorKind::InvalidResult,
                "Internal Quill failure; recreate the handle",
            ))
        }
    };
    QuillBuffer::from_reply(reply)
}

unsafe fn bytes<'a>(data: *const u8, len: usize) -> Result<&'a [u8], Error> {
    if len == 0 {
        return Ok(&[]);
    }
    if data.is_null() || len > isize::MAX as usize {
        return Err(invalid("Invalid input buffer"));
    }
    Ok(unsafe { slice::from_raw_parts(data, len) })
}

/// Execute one UTF-8 JSON command. The result must be freed with `quill_buffer_free`.
///
/// # Safety
/// `handle` must be a live Quill handle or null. Nonempty `data` must point to
/// at least `len` readable bytes until this call returns. No concurrent call
/// may access the same handle, including destruction.
#[no_mangle]
pub unsafe extern "C" fn quill_execute(
    handle: *mut QuillHandle,
    data: *const u8,
    len: usize,
) -> QuillBuffer {
    perform(handle, |handle| {
        let input = unsafe { bytes(data, len) }?;
        let command = serde_json::from_slice(input)
            .map_err(|error| invalid(format!("Invalid command: {error}")))?;
        handle.execute(command)
    })
}

/// Deliver raw HTTP bytes without encoding a byte array in JSON. The ID is
/// UTF-8 and the chunk may contain arbitrary binary data or split UTF-8 text.
///
/// # Safety
/// The handle and both buffers must obey the same rules as `quill_execute`.
#[no_mangle]
pub unsafe extern "C" fn quill_http_data(
    handle: *mut QuillHandle,
    id: *const u8,
    id_len: usize,
    data: *const u8,
    len: usize,
) -> QuillBuffer {
    perform(handle, |handle| {
        let operation_id = std::str::from_utf8(unsafe { bytes(id, id_len) }?)
            .map_err(|_| invalid("Invalid HTTP operation ID"))?;
        let data = unsafe { bytes(data, len) }?;
        Ok(Reply::actions(handle.runtime.http_data(operation_id, data)))
    })
}

/// Release one response buffer exactly once, using the original pointer and length.
///
/// # Safety
/// `buffer` must be an unchanged value returned by this library and not yet freed.
#[no_mangle]
pub unsafe extern "C" fn quill_buffer_free(buffer: QuillBuffer) {
    if !buffer.data.is_null() {
        drop(unsafe { Box::from_raw(ptr::slice_from_raw_parts_mut(buffer.data, buffer.len)) });
    }
}
