//! Host-driven agent execution. The host performs asynchronous I/O and feeds its
//! results back to the harness; each transition returns the next actions.
pub mod agent;
pub mod context;
pub mod diagnostics;
pub mod error;
pub mod ffi;
pub mod mcp;
pub mod message;
pub mod model;
pub mod runtime;
pub mod session;
pub mod tool;

pub use agent::{Action, Harness, HarnessConfig, RunOptions, TurnEvent, TurnEventKind};
pub use context::{ContextBudget, ContextBudgetReport};
pub use diagnostics::LogEvent;
pub use error::{Error, ErrorKind};
pub use message::{Message, MessageContent, TurnContext, TurnRequest, TurnResult};
pub use model::{ModelReply, ModelRequest};
pub use runtime::Runtime;
pub use session::Session;
pub use tool::{ToolCall, ToolDescriptor};

pub(crate) fn new_id() -> String {
    uuid::Uuid::new_v4().hyphenated().to_string().to_uppercase()
}
