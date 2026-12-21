use super::protocol_error;
use crate::Error;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, time::Instant};

const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

/// The host must use the supplied HTTPS URL, reject redirects, enforce the
/// timeout, validate TLS and deliver response events in order.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRequest {
    pub operation_id: String,
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
    pub timeout_ms: u64,
}

pub(crate) struct Response {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub rpc: Option<Value>,
}

pub(crate) struct Exchange {
    pub request: HttpRequest,
    pub request_id: Option<u64>,
    pub started: Instant,
    status: Option<u16>,
    headers: BTreeMap<String, String>,
    sse: bool,
    received: usize,
    buffer: Vec<u8>,
    data_lines: Vec<Vec<u8>>,
}

impl Exchange {
    pub fn new(request: HttpRequest, request_id: Option<u64>) -> Self {
        Self {
            request,
            request_id,
            started: Instant::now(),
            status: None,
            headers: BTreeMap::new(),
            sse: false,
            received: 0,
            buffer: Vec::new(),
            data_lines: Vec::new(),
        }
    }

    pub fn status(&self) -> Option<u16> {
        self.status
    }

    pub fn head(
        &mut self,
        status: u16,
        headers: BTreeMap<String, String>,
    ) -> Result<Option<Response>, Error> {
        if self.status.is_some() {
            return Err(protocol_error("Duplicate MCP HTTP response headers"));
        }
        self.status = Some(status);
        self.headers = headers
            .into_iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value))
            .collect();
        if !(200..300).contains(&status) {
            return Err(protocol_error(format!("MCP Server returned HTTP {status}")));
        }
        if self.request_id.is_none() {
            if status == 202 || status == 204 {
                return Ok(Some(self.response(None)));
            }
            return Ok(None);
        }
        let mime = self.headers.get("content-type").map(|value| {
            value
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        });
        self.sse = mime.as_deref() == Some("text/event-stream");
        if !self.sse && mime.as_deref() != Some("application/json") {
            return Err(protocol_error("Unsupported MCP HTTP response content type"));
        }
        Ok(None)
    }

    pub fn chunk(&mut self, data: &[u8]) -> Result<Option<Response>, Error> {
        if self.status.is_none() {
            return Err(protocol_error("MCP response data preceded headers"));
        }
        self.received = self.received.saturating_add(data.len());
        if self.received > MAX_RESPONSE_BYTES {
            return Err(protocol_error("MCP response exceeds 2 MiB"));
        }
        self.buffer.extend_from_slice(data);
        if self.sse {
            return self.consume_sse(false);
        }
        Ok(None)
    }

    pub fn finish(&mut self) -> Result<Response, Error> {
        if self.status.is_none() {
            return Err(protocol_error("MCP HTTP response was missing headers"));
        }
        if self.request_id.is_none() && self.buffer.is_empty() {
            return Ok(self.response(None));
        }
        if self.sse {
            if let Some(response) = self.consume_sse(true)? {
                return Ok(response);
            }
        } else {
            let value: Value = serde_json::from_slice(&self.buffer)
                .map_err(|_| protocol_error("Invalid MCP JSON response"))?;
            if self.matches(&value) {
                return Ok(self.response(Some(value)));
            }
        }
        Err(protocol_error(
            "MCP did not return a matching JSON-RPC response",
        ))
    }

    fn response(&self, rpc: Option<Value>) -> Response {
        Response {
            status: self.status.unwrap_or_default(),
            headers: self.headers.clone(),
            rpc,
        }
    }

    fn matches(&self, value: &Value) -> bool {
        self.request_id.is_some()
            && value.get("jsonrpc").and_then(Value::as_str) == Some("2.0")
            && value.get("id").and_then(Value::as_u64) == self.request_id
    }

    fn consume_sse(&mut self, eof: bool) -> Result<Option<Response>, Error> {
        let mut consumed = 0;
        while consumed < self.buffer.len() {
            let line_end = self.buffer[consumed..]
                .iter()
                .position(|byte| matches!(byte, b'\n' | b'\r'))
                .map(|offset| consumed + offset);
            let Some(end) = line_end.or(eof.then_some(self.buffer.len())) else {
                break;
            };
            if end < self.buffer.len()
                && self.buffer[end] == b'\r'
                && end + 1 == self.buffer.len()
                && !eof
            {
                break;
            }
            let line = &self.buffer[consumed..end];
            if line.is_empty() {
                if let Some(response) = self.event()? {
                    return Ok(Some(response));
                }
            } else if let Some(value) = line.strip_prefix(b"data:") {
                self.data_lines
                    .push(value.strip_prefix(b" ").unwrap_or(value).to_vec());
            } else if line == b"data" {
                self.data_lines.push(Vec::new());
            }
            consumed = if end == self.buffer.len() {
                end
            } else if self.buffer[end] == b'\r' && self.buffer.get(end + 1) == Some(&b'\n') {
                end + 2
            } else {
                end + 1
            };
        }
        self.buffer.drain(..consumed);
        if eof {
            return self.event();
        }
        Ok(None)
    }

    fn event(&mut self) -> Result<Option<Response>, Error> {
        if self.data_lines.is_empty() {
            return Ok(None);
        }
        let data = std::mem::take(&mut self.data_lines).join(&b'\n');
        let value: Value = serde_json::from_slice(&data)
            .map_err(|_| protocol_error("Invalid MCP SSE JSON event"))?;
        if self.matches(&value) {
            return Ok(Some(self.response(Some(value))));
        }
        // Notifications and unmatched response IDs are not this request's result.
        Ok(None)
    }
}
