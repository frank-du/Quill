//! MCP tools over host-provided Streamable HTTP transport.
mod client;
mod store;
mod transport;

pub use client::{McpAction, McpClient, McpResult};
pub(crate) use store::model_tool_result;
pub use store::{external_name, McpServer, McpStore, McpTool};
pub use transport::HttpRequest;

use crate::{Error, ErrorKind};

pub(crate) fn protocol_error(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Mcp, message)
}
