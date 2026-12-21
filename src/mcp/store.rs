use super::protocol_error;
use crate::{new_id, Error, ToolDescriptor};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use url::Url;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTool {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub input_schema: Value,
}

impl McpTool {
    pub fn descriptor(&self, server_id: &str) -> Option<ToolDescriptor> {
        if self.input_schema.get("type").and_then(Value::as_str) != Some("object") {
            return None;
        }
        Some(ToolDescriptor::new(
            external_name(server_id, &self.name),
            self.description.as_deref().unwrap_or(&self.name),
            self.input_schema.clone(),
        ))
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    pub server_id: String,
    pub name: String,
    pub endpoint: String,
    #[serde(default, rename = "tools", alias = "selectedToolNames")]
    pub selected_tool_names: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_tool_definitions: Option<Vec<McpTool>>,
}

impl McpServer {
    pub fn needs_discovery(&self) -> bool {
        !self.selected_tool_names.is_empty()
            && self.cached_tool_definitions.as_ref().is_none_or(|tools| {
                !self
                    .selected_tool_names
                    .iter()
                    .all(|name| tools.iter().any(|tool| &tool.name == name))
            })
    }

    pub fn selected_tools(&self) -> impl Iterator<Item = &McpTool> {
        self.cached_tool_definitions
            .iter()
            .flatten()
            .filter(|tool| self.selected_tool_names.contains(&tool.name))
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "Vec<McpServer>", into = "Vec<McpServer>")]
pub struct McpStore {
    servers: Vec<McpServer>,
}

impl McpStore {
    pub fn new(servers: Vec<McpServer>) -> Result<Self, Error> {
        let mut store = Self::default();
        for mut server in servers {
            server.endpoint = validate_endpoint(&server.endpoint)?;
            server.name = server.name.trim().to_owned();
            if server.name.is_empty()
                || server.server_id.trim().is_empty()
                || store.servers.iter().any(|entry| {
                    entry.server_id == server.server_id || entry.endpoint == server.endpoint
                })
            {
                return Err(protocol_error(
                    "MCP Server IDs and endpoints must be unique, and names nonempty",
                ));
            }
            dedup_names(&mut server.selected_tool_names);
            if let Some(tools) = &server.cached_tool_definitions {
                validate_tools(tools)?;
            }
            store.servers.push(server);
        }
        Ok(store)
    }

    pub fn servers(&self) -> &[McpServer] {
        &self.servers
    }
    pub fn get(&self, server_id: &str) -> Option<&McpServer> {
        self.servers
            .iter()
            .find(|server| server.server_id == server_id)
    }

    pub fn add(&mut self, name: &str, endpoint: &str) -> Result<&McpServer, Error> {
        let endpoint = validate_endpoint(endpoint)?;
        let name = name.trim();
        if name.is_empty()
            || self
                .servers
                .iter()
                .any(|server| server.endpoint == endpoint)
        {
            return Err(protocol_error(
                "MCP Server name is empty or endpoint already exists",
            ));
        }
        self.servers.push(McpServer {
            server_id: new_id().to_lowercase(),
            name: name.to_owned(),
            endpoint,
            selected_tool_names: Vec::new(),
            cached_tool_definitions: None,
        });
        Ok(self.servers.last().expect("server was inserted"))
    }

    pub fn remove(&mut self, server_id: &str) -> bool {
        let before = self.servers.len();
        self.servers.retain(|server| server.server_id != server_id);
        self.servers.len() != before
    }

    pub fn select(&mut self, server_id: &str, mut names: Vec<String>) -> Result<(), Error> {
        let server = self
            .servers
            .iter_mut()
            .find(|server| server.server_id == server_id)
            .ok_or_else(|| protocol_error("Unknown MCP Server"))?;
        dedup_names(&mut names);
        server.selected_tool_names = names;
        Ok(())
    }

    pub fn cache(&mut self, server_id: &str, tools: Vec<McpTool>) -> Result<(), Error> {
        validate_tools(&tools)?;
        let server = self
            .servers
            .iter_mut()
            .find(|server| server.server_id == server_id)
            .ok_or_else(|| protocol_error("Unknown MCP Server"))?;
        server.cached_tool_definitions = Some(tools);
        Ok(())
    }
}

impl TryFrom<Vec<McpServer>> for McpStore {
    type Error = Error;
    fn try_from(servers: Vec<McpServer>) -> Result<Self, Error> {
        Self::new(servers)
    }
}

impl From<McpStore> for Vec<McpServer> {
    fn from(store: McpStore) -> Self {
        store.servers
    }
}

pub(crate) fn validate_endpoint(endpoint: &str) -> Result<String, Error> {
    let url =
        Url::parse(endpoint.trim()).map_err(|_| protocol_error("Invalid MCP HTTPS endpoint"))?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(protocol_error(
            "MCP endpoint must be HTTPS without credentials or fragment",
        ));
    }
    Ok(url.to_string())
}

fn dedup_names(names: &mut Vec<String>) {
    let mut seen = HashSet::new();
    names.retain(|name| !name.is_empty() && seen.insert(name.clone()));
}

pub(crate) fn validate_tools(tools: &[McpTool]) -> Result<(), Error> {
    let mut seen = HashSet::new();
    for tool in tools {
        if tool.name.trim().is_empty() || !tool.input_schema.is_object() || !seen.insert(&tool.name)
        {
            return Err(protocol_error("Invalid or duplicate MCP tool definition"));
        }
    }
    Ok(())
}

/// Matches the OC NativeHarness provider's stable, model-compatible alias.
pub fn external_name(server_id: &str, name: &str) -> String {
    let hash = Sha256::digest(format!("{server_id}/{name}").as_bytes());
    let clean: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    format!(
        "mcp_{clean}_{:02x}{:02x}{:02x}{:02x}",
        hash[0], hash[1], hash[2], hash[3]
    )
}

/// Preserve structured data and distinct text blocks; omit exactly repeated JSON text.
pub(crate) fn model_tool_result(result: &Map<String, Value>) -> Map<String, Value> {
    let mut data = Map::new();
    let structured = result
        .get("structuredContent")
        .filter(|value| value.is_object());
    if let Some(structured) = structured {
        data.insert("structuredContent".into(), structured.clone());
    }
    if let Some(content) = result.get("content").and_then(Value::as_array) {
        let mut blocks = Vec::new();
        for item in content {
            match item.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(text) = item.get("text").and_then(Value::as_str) {
                        let duplicate = structured.is_some_and(|structured| {
                            serde_json::from_str::<Value>(text)
                                .is_ok_and(|parsed| &parsed == structured)
                        });
                        if !duplicate {
                            blocks.push(Value::String(text.to_owned()));
                        }
                    }
                }
                Some(kind) => blocks.push(json!({"type":kind,"unsupportedByTextModel":true})),
                None => {}
            }
        }
        if !blocks.is_empty() || structured.is_none() {
            data.insert("content".into(), Value::Array(blocks));
        }
    }
    data.insert(
        "isError".into(),
        Value::Bool(
            result
                .get("isError")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ),
    );
    data
}
