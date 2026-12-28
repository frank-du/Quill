use crate::{new_id, ContextBudgetReport, ToolCall};
use serde::{de, ser, Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

/// OC-compatible message with optional identifiers for restored older history.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub message_id: Option<String>,
    pub turn_id: Option<String>,
    pub content: MessageContent,
    /// Extra fields supplied by a host, retained through restore and replay.
    pub metadata: Map<String, Value>,
}

impl Serialize for Message {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = self.metadata.clone();
        for key in ["role", "messageId", "turnId", "id", "callId", "toolCallId"] {
            fields.remove(key);
        }
        let content = serde_json::to_value(&self.content).map_err(ser::Error::custom)?;
        let Value::Object(content) = content else {
            return Err(ser::Error::custom("Message content is not an object"));
        };
        fields.extend(content);
        if let Some(id) = &self.message_id {
            fields.insert("messageId".into(), Value::String(id.clone()));
        }
        if let Some(id) = &self.turn_id {
            fields.insert("turnId".into(), Value::String(id.clone()));
        }
        fields.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Message {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut fields = Map::<String, Value>::deserialize(deserializer)?;
        let message_id = fields.remove("messageId").or_else(|| fields.remove("id"));
        let turn_id = fields.remove("turnId");
        let message_id = message_id
            .map(serde_json::from_value)
            .transpose()
            .map_err(de::Error::custom)?;
        let turn_id = turn_id
            .map(serde_json::from_value)
            .transpose()
            .map_err(de::Error::custom)?;
        let content: MessageContent =
            serde_json::from_value(Value::Object(fields.clone())).map_err(de::Error::custom)?;
        fields.remove("role");
        fields.remove("id");
        match &content {
            MessageContent::User { .. } | MessageContent::Assistant { .. } => {
                fields.remove("text");
            }
            MessageContent::ToolCall { .. } => {
                for key in ["toolCallId", "callId", "name", "arguments"] {
                    fields.remove(key);
                }
            }
            MessageContent::Tool { .. } => {
                for key in ["toolCallId", "callId", "name", "data"] {
                    fields.remove(key);
                }
            }
        }
        Ok(Self {
            message_id,
            turn_id,
            content,
            metadata: fields,
        })
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum MessageContent {
    User {
        text: String,
    },
    Assistant {
        text: String,
    },
    ToolCall {
        #[serde(rename = "toolCallId", alias = "callId")]
        tool_call_id: String,
        name: String,
        arguments: Map<String, Value>,
    },
    Tool {
        #[serde(rename = "toolCallId", alias = "callId")]
        tool_call_id: String,
        name: String,
        data: Map<String, Value>,
    },
}

impl Message {
    pub fn new(turn_id: &str, content: MessageContent) -> Self {
        Self {
            message_id: Some(new_id()),
            turn_id: Some(turn_id.to_owned()),
            content,
            metadata: Map::new(),
        }
    }

    pub(crate) fn tool_call(turn_id: &str, call: &ToolCall) -> Self {
        Self::new(
            turn_id,
            MessageContent::ToolCall {
                tool_call_id: call.tool_call_id.clone(),
                name: call.name.clone(),
                arguments: call.arguments.clone(),
            },
        )
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnContext {
    pub instructions: String,
    pub content: String,
    pub sources: Vec<Value>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnRequest {
    pub session_id: String,
    pub turn_id: String,
    pub history: Vec<Message>,
    pub input: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<TurnContext>,
    #[serde(default)]
    pub tool_names: Vec<String>,
}

impl TurnRequest {
    pub fn new(
        session_id: impl Into<String>,
        history: Vec<Message>,
        input: impl Into<String>,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            turn_id: new_id(),
            history,
            input: input.into(),
            context: None,
            tool_names: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnResult {
    pub session_id: String,
    pub turn_id: String,
    pub answer: String,
    pub new_messages: Vec<Message>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_context_budget: Option<ContextBudgetReport>,
}
