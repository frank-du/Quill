use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

/// A JSON event with OC-compatible correlation fields. The host decides
/// whether and where to retain events. Full request snapshots may contain user data.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEvent {
    pub event: String,
    pub timestamp: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replay_id: Option<String>,
    pub details: Value,
}

impl LogEvent {
    pub fn turn(event: &str, session_id: &str, turn_id: &str, details: Value) -> Self {
        Self {
            event: event.into(),
            timestamp: timestamp(),
            session_id: Some(session_id.into()),
            turn_id: Some(turn_id.into()),
            replay_id: None,
            details,
        }
    }

    pub fn unscoped(event: &str, details: Value) -> Self {
        Self {
            event: event.into(),
            timestamp: timestamp(),
            session_id: None,
            turn_id: None,
            replay_id: None,
            details,
        }
    }

    pub fn replay(event: &str, replay_id: &str, details: Value) -> Self {
        Self {
            event: event.into(),
            timestamp: timestamp(),
            session_id: None,
            turn_id: None,
            replay_id: Some(replay_id.into()),
            details,
        }
    }
}

fn timestamp() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}
