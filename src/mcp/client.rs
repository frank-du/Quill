use super::{
    protocol_error,
    store::{validate_endpoint, validate_tools},
    transport::{Exchange, Response},
    HttpRequest, McpTool,
};
use crate::{new_id, Error, ErrorKind};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};

const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const MAX_PAGES: usize = 128;
const MAX_TOOLS: usize = 4096;
const HTTP_TIMEOUT_MS: u64 = 30_000;

#[derive(Debug)]
pub enum McpResult {
    Tools(Vec<McpTool>),
    ToolResult(Map<String, Value>),
}

#[derive(Debug)]
pub enum McpAction {
    Http(HttpRequest),
    CancelHttp(String),
    Log { name: &'static str, details: Value },
    Finished(Result<McpResult, Error>),
}

enum Operation {
    Discover {
        tools: Vec<McpTool>,
        cursors: HashSet<String>,
    },
    Call {
        name: String,
        arguments: Map<String, Value>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Initialize,
    Initialized,
    List,
    Call,
}

impl Phase {
    fn method(self) -> &'static str {
        match self {
            Self::Initialize => "initialize",
            Self::Initialized => "notifications/initialized",
            Self::List => "tools/list",
            Self::Call => "tools/call",
        }
    }
}

/// Protocol-only, single-operation MCP client. One operation may issue several
/// HTTP POSTs. The host feeds response headers, chunks and completion by ID.
pub struct McpClient {
    endpoint: String,
    protocol_version: Option<String>,
    session_id: Option<String>,
    next_id: u64,
    operation: Option<Operation>,
    pending: Option<(Phase, Exchange)>,
    logging_enabled: bool,
}

impl McpClient {
    pub fn new(endpoint: &str) -> Result<Self, Error> {
        Ok(Self {
            endpoint: validate_endpoint(endpoint)?,
            protocol_version: None,
            session_id: None,
            next_id: 0,
            operation: None,
            pending: None,
            logging_enabled: false,
        })
    }

    pub fn set_logging(&mut self, enabled: bool) {
        self.logging_enabled = enabled;
    }
    pub fn is_busy(&self) -> bool {
        self.operation.is_some()
    }
    pub fn owns_request(&self, operation_id: &str) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|(_, exchange)| exchange.request.operation_id == operation_id)
    }

    pub fn discover(&mut self) -> Result<Vec<McpAction>, Error> {
        self.begin(Operation::Discover {
            tools: Vec::new(),
            cursors: HashSet::new(),
        })
    }

    pub fn call(
        &mut self,
        name: String,
        arguments: Map<String, Value>,
    ) -> Result<Vec<McpAction>, Error> {
        if name.is_empty() {
            return Err(protocol_error("MCP tool name is empty"));
        }
        self.begin(Operation::Call { name, arguments })
    }

    fn begin(&mut self, operation: Operation) -> Result<Vec<McpAction>, Error> {
        if self.is_busy() {
            return Err(Error::new(ErrorKind::Busy, "MCP client is busy"));
        }
        self.operation = Some(operation);
        if self.protocol_version.is_some() {
            return Ok(self.operation_request());
        }
        Ok(self.rpc(Phase::Initialize,Some(json!({"protocolVersion":VERSIONS[0],"capabilities":{},"clientInfo":{"name":"Quill","version":env!("CARGO_PKG_VERSION")}}))))
    }

    fn operation_request(&mut self) -> Vec<McpAction> {
        match &self.operation {
            Some(Operation::Discover { .. }) => self.rpc(Phase::List, Some(json!({}))),
            Some(Operation::Call { name, arguments }) => self.rpc(
                Phase::Call,
                Some(json!({"name":name,"arguments":arguments})),
            ),
            None => Vec::new(),
        }
    }

    fn headers(&self) -> BTreeMap<String, String> {
        let mut headers = BTreeMap::from([
            ("Content-Type".into(), "application/json".into()),
            (
                "Accept".into(),
                "application/json, text/event-stream".into(),
            ),
        ]);
        if let Some(version) = &self.protocol_version {
            headers.insert("MCP-Protocol-Version".into(), version.clone());
        }
        if let Some(session) = &self.session_id {
            headers.insert("Mcp-Session-Id".into(), session.clone());
        }
        headers
    }

    fn rpc(&mut self, phase: Phase, params: Option<Value>) -> Vec<McpAction> {
        let id = if phase == Phase::Initialized {
            None
        } else {
            self.next_id += 1;
            Some(self.next_id)
        };
        let mut body = json!({"jsonrpc":"2.0","method":phase.method()});
        if let Some(id) = id {
            body["id"] = json!(id);
        }
        if let Some(params) = params {
            body["params"] = params;
        }
        let request = HttpRequest {
            operation_id: new_id(),
            method: "POST".into(),
            url: self.endpoint.clone(),
            headers: self.headers(),
            body: Some(body.clone()),
            timeout_ms: HTTP_TIMEOUT_MS,
        };
        self.pending = Some((phase, Exchange::new(request.clone(), id)));
        let mut actions = Vec::new();
        if self.logging_enabled {
            actions.push(McpAction::Log {
                name: "mcp.request",
                details: json!({"endpoint":self.endpoint,"method":phase.method(),"rpc":body}),
            });
        }
        actions.push(McpAction::Http(request));
        actions
    }

    pub fn http_head(
        &mut self,
        id: &str,
        status: u16,
        headers: BTreeMap<String, String>,
    ) -> Vec<McpAction> {
        self.feed(id, |exchange| exchange.head(status, headers), true)
    }

    pub fn http_data(&mut self, id: &str, data: &[u8]) -> Vec<McpAction> {
        self.feed(id, |exchange| exchange.chunk(data), true)
    }

    pub fn http_finished(&mut self, id: &str) -> Vec<McpAction> {
        self.feed(id, |exchange| exchange.finish().map(Some), false)
    }

    pub fn http_failed(&mut self, id: &str, error: Error) -> Vec<McpAction> {
        self.feed(id, |_| Err(error), false)
    }

    fn feed(
        &mut self,
        id: &str,
        read: impl FnOnce(&mut Exchange) -> Result<Option<Response>, Error>,
        abort: bool,
    ) -> Vec<McpAction> {
        if !self.owns_request(id) {
            return Vec::new();
        }
        let Some((_, exchange)) = &mut self.pending else {
            return Vec::new();
        };
        match read(exchange) {
            Ok(None) => Vec::new(),
            Ok(Some(response)) => self.resolve(Ok(response), abort),
            Err(error) => self.resolve(Err(error), abort),
        }
    }

    fn resolve(&mut self, response: Result<Response, Error>, abort: bool) -> Vec<McpAction> {
        let Some((phase, exchange)) = self.pending.take() else {
            return Vec::new();
        };
        let mut actions = Vec::new();
        if abort {
            actions.push(McpAction::CancelHttp(exchange.request.operation_id.clone()));
        }
        let mut details = self.logging_enabled.then(|| json!({"endpoint":self.endpoint,"method":phase.method(),"seconds":exchange.started.elapsed().as_secs_f64(),"httpStatus":exchange.status().unwrap_or_default()}));
        let outcome = response.and_then(|response| {
            if let Some(details) = &mut details {
                details["httpStatus"] = json!(response.status);
                if let Some(rpc) = &response.rpc {
                    details["rpc"] = rpc.clone();
                }
            }
            self.advance(phase, response)
        });
        if let Some(mut details) = details {
            if let Err(error) = &outcome {
                details["error"] = json!(error.message);
            }
            actions.push(McpAction::Log {
                name: "mcp.response",
                details,
            });
        }
        match outcome {
            Ok(next) => actions.extend(next),
            Err(error) => {
                let finished = self.finish(Err(error));
                if exchange.status() == Some(404) {
                    self.protocol_version = None;
                    self.session_id = None;
                } else if matches!(phase, Phase::Initialize | Phase::Initialized) {
                    if let Ok(Some(request)) = self.close() {
                        actions.push(McpAction::Http(request));
                    }
                }
                actions.extend(finished);
            }
        }
        actions
    }

    fn advance(&mut self, phase: Phase, response: Response) -> Result<Vec<McpAction>, Error> {
        if phase == Phase::Initialized {
            return Ok(self.operation_request());
        }
        let rpc = response
            .rpc
            .ok_or_else(|| protocol_error("Missing MCP JSON-RPC response"))?;
        if let Some(error) = rpc.get("error") {
            return Err(protocol_error(
                error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("MCP JSON-RPC error"),
            ));
        }
        let result = rpc
            .get("result")
            .and_then(Value::as_object)
            .ok_or_else(|| protocol_error("Invalid MCP JSON-RPC result"))?;
        match phase {
            Phase::Initialize => {
                let version = result
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .filter(|version| VERSIONS.contains(version))
                    .ok_or_else(|| protocol_error("Incompatible MCP protocol version"))?;
                if let Some(session) = response.headers.get("mcp-session-id") {
                    if session.is_empty()
                        || !session.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
                    {
                        return Err(protocol_error("Invalid MCP session identifier"));
                    }
                    self.session_id = Some(session.clone());
                }
                self.protocol_version = Some(version.to_owned());
                Ok(self.rpc(Phase::Initialized, None))
            }
            Phase::List => {
                let page: Vec<McpTool> = serde_json::from_value(
                    result
                        .get("tools")
                        .cloned()
                        .ok_or_else(|| protocol_error("Missing MCP tool list"))?,
                )
                .map_err(|_| protocol_error("Invalid MCP tool definitions"))?;
                let Some(Operation::Discover { tools, cursors }) = &mut self.operation else {
                    return Err(protocol_error("Unexpected MCP tool list"));
                };
                if tools.len().saturating_add(page.len()) > MAX_TOOLS {
                    return Err(protocol_error("MCP tool list exceeds limit"));
                }
                tools.extend(page);
                match result.get("nextCursor") {
                    None | Some(Value::Null) => {
                        validate_tools(tools)?;
                        let tools = std::mem::take(tools);
                        Ok(self.finish(Ok(McpResult::Tools(tools))))
                    }
                    Some(Value::String(cursor))
                        if !cursor.is_empty()
                            && cursors.len() < MAX_PAGES
                            && cursors.insert(cursor.clone()) =>
                    {
                        Ok(self.rpc(Phase::List, Some(json!({"cursor":cursor}))))
                    }
                    _ => Err(protocol_error(
                        "Invalid, repeated or excessive MCP list cursor",
                    )),
                }
            }
            Phase::Call => Ok(self.finish(Ok(McpResult::ToolResult(result.clone())))),
            Phase::Initialized => unreachable!(),
        }
    }

    fn finish(&mut self, outcome: Result<McpResult, Error>) -> Vec<McpAction> {
        self.operation = None;
        self.pending = None;
        vec![McpAction::Finished(outcome)]
    }

    pub fn cancel(&mut self) -> Vec<McpAction> {
        if !self.is_busy() {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut incomplete_handshake = false;
        if let Some((phase, exchange)) = self.pending.take() {
            actions.push(McpAction::CancelHttp(exchange.request.operation_id));
            if self.logging_enabled {
                actions.push(McpAction::Log{name:"mcp.response",details:json!({"endpoint":self.endpoint,"method":phase.method(),"seconds":exchange.started.elapsed().as_secs_f64(),"error":"cancelled"})});
            }
            incomplete_handshake = matches!(phase, Phase::Initialize | Phase::Initialized);
        }
        let finished = self.finish(Err(Error::cancelled()));
        if incomplete_handshake {
            if let Ok(Some(request)) = self.close() {
                actions.push(McpAction::Http(request));
            }
        }
        actions.extend(finished);
        actions
    }

    /// End a negotiated session. The DELETE is best-effort; the client resets
    /// immediately and may be reused. There is no request if no session ID exists.
    pub fn close(&mut self) -> Result<Option<HttpRequest>, Error> {
        if self.is_busy() {
            return Err(Error::new(
                ErrorKind::Busy,
                "Cancel active MCP operation before closing",
            ));
        }
        let request = self.session_id.as_ref().map(|_| HttpRequest {
            operation_id: new_id(),
            method: "DELETE".into(),
            url: self.endpoint.clone(),
            headers: self.headers(),
            body: None,
            timeout_ms: HTTP_TIMEOUT_MS,
        });
        self.protocol_version = None;
        self.session_id = None;
        Ok(request)
    }
}
