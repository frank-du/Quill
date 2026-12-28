use crate::{Message, ToolCall, ToolDescriptor, TurnContext};
use serde::{Deserialize, Serialize};

/// A complete model input, with the same JSON representation as an OC snapshot.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRequest {
    pub messages: Vec<Message>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<TurnContext>,
    pub tools: Vec<ToolDescriptor>,
    /// Number of messages at the end of a budgeted request belonging to this turn.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub current_turn_message_count: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelReply {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call: Option<ToolCall>,
}

impl ModelReply {
    pub fn answer(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tool_call: None,
        }
    }

    pub fn call(tool_call: ToolCall) -> Self {
        Self {
            text: String::new(),
            tool_call: Some(tool_call),
        }
    }
}
