use crate::{new_id, Error, ErrorKind, Message, MessageContent, TurnRequest, TurnResult};
use serde::{Deserialize, Serialize};

/// The host owns persistence. A session reserves one turn until it is committed
/// or discarded; failed and cancelled turns never enter its history.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", try_from = "SessionSnapshot")]
pub struct Session {
    version: u32,
    session_id: String,
    history: Vec<Message>,
    #[serde(skip)]
    pending_turn: Option<String>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Self::restore(new_id(), Vec::new())
    }

    pub fn restore(session_id: String, mut history: Vec<Message>) -> Self {
        let mut current_turn = new_id();
        for message in &mut history {
            if let Some(turn_id) = message.turn_id.as_ref().filter(|id| !id.is_empty()) {
                current_turn = turn_id.clone();
            } else {
                if matches!(message.content, MessageContent::User { .. }) {
                    current_turn = new_id();
                }
                message.turn_id = Some(current_turn.clone());
            }
            if message.message_id.as_ref().is_none_or(String::is_empty) {
                message.message_id = Some(new_id());
            }
        }
        Self {
            version: 2,
            session_id,
            history,
            pending_turn: None,
        }
    }

    pub fn id(&self) -> &str {
        &self.session_id
    }
    pub fn history(&self) -> &[Message] {
        &self.history
    }
    pub fn is_busy(&self) -> bool {
        self.pending_turn.is_some()
    }

    pub fn begin(&mut self, input: impl Into<String>) -> Result<TurnRequest, Error> {
        if self.is_busy() {
            return Err(Error::new(
                ErrorKind::Busy,
                "Session already has a pending turn",
            ));
        }
        let request = TurnRequest::new(self.session_id.clone(), self.history.clone(), input);
        self.pending_turn = Some(request.turn_id.clone());
        Ok(request)
    }

    pub fn commit(&mut self, result: TurnResult) -> Result<(), Error> {
        if result.session_id != self.session_id
            || self.pending_turn.as_deref() != Some(&result.turn_id)
        {
            return Err(Error::new(
                ErrorKind::InvalidResult,
                "Result does not belong to the pending session turn",
            ));
        }
        self.history.extend(result.new_messages);
        self.pending_turn = None;
        Ok(())
    }

    pub fn discard(&mut self, turn_id: &str) -> bool {
        if self.pending_turn.as_deref() == Some(turn_id) {
            self.pending_turn = None;
            return true;
        }
        false
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionSnapshot {
    #[serde(default)]
    version: Option<u32>,
    #[serde(alias = "sessionID")]
    session_id: String,
    history: Vec<Message>,
}

impl TryFrom<SessionSnapshot> for Session {
    type Error = Error;

    fn try_from(snapshot: SessionSnapshot) -> Result<Self, Error> {
        if !matches!(snapshot.version, None | Some(1 | 2)) || snapshot.session_id.is_empty() {
            return Err(Error::new(
                ErrorKind::InvalidRequest,
                "Invalid session snapshot version or ID",
            ));
        }
        Ok(Self::restore(snapshot.session_id, snapshot.history))
    }
}
