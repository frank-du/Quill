//! Selects a suffix of whole conversation turns using host-measured token counts.
use crate::{Error, ErrorKind, Message, MessageContent};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// The model's context window and output reservation for a turn.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextBudget {
    pub context_tokens: u64,
    pub reserved_output_tokens: u64,
    #[serde(default)]
    pub uses_estimated_input: bool,
}

impl ContextBudget {
    pub(crate) fn validate(self) -> Result<(), Error> {
        if self.reserved_output_tokens >= self.context_tokens {
            return Err(Error::new(
                ErrorKind::InvalidRequest,
                "Context window must leave a positive input token budget",
            ));
        }
        Ok(())
    }

    pub(crate) fn input_limit(self) -> u64 {
        self.context_tokens - self.reserved_output_tokens
    }

    pub(crate) fn report(
        self,
        available: usize,
        retained: usize,
        tokens: Option<u64>,
    ) -> ContextBudgetReport {
        let (input_tokens, estimated_input_tokens) = if self.uses_estimated_input {
            (None, tokens)
        } else {
            (tokens, None)
        };
        ContextBudgetReport {
            context_tokens: self.context_tokens,
            reserved_output_tokens: self.reserved_output_tokens,
            history_turns_available: available,
            history_turns_retained: retained,
            input_tokens,
            estimated_input_tokens,
        }
    }
}

/// Budget details for one generation, serializable with the OC field names.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextBudgetReport {
    pub context_tokens: u64,
    pub reserved_output_tokens: u64,
    pub history_turns_available: usize,
    pub history_turns_retained: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_input_tokens: Option<u64>,
}

/// Work with ranges into the host's history, so each candidate only copies the
/// messages it sends to the model adapter.
pub(crate) fn complete_turns(history: &[Message]) -> Vec<Range<usize>> {
    let mut start = None;
    let mut turns = Vec::new();
    for (index, message) in history.iter().enumerate() {
        match message.content {
            MessageContent::User { .. } => start = Some(index),
            MessageContent::Assistant { .. } => {
                if let Some(start) = start.take() {
                    let (pairs, remainder) = history[start + 1..index].as_chunks::<2>();
                    if remainder.is_empty() && pairs.iter().all(complete_pair) {
                        turns.push(start..index + 1);
                    }
                }
            }
            _ => {}
        }
    }
    turns
}

fn complete_pair(pair: &[Message; 2]) -> bool {
    matches!((&pair[0].content, &pair[1].content),
        (MessageContent::ToolCall { tool_call_id: call, .. }, MessageContent::Tool { tool_call_id: result, .. })
            if !call.is_empty() && call == result)
}

/// The adapter measures full candidates. Start with just the current messages,
/// then grow the window exponentially. After overflow, bisect the remaining
/// choices using the model adapter's nondecreasing token counts.
#[derive(Clone, Copy, Default)]
pub(crate) struct Selection {
    pub(crate) count: usize,
    best_fit: Option<(usize, u64)>,
    first_over: Option<usize>,
}

pub(crate) enum SelectionStep {
    MeasureAgain,
    Fit { count: usize, tokens: u64 },
    OverLimit,
}

impl Selection {
    pub(crate) fn measured(
        &mut self,
        tokens: Option<u64>,
        input_limit: u64,
        available: usize,
    ) -> SelectionStep {
        if let Some(tokens) = tokens.filter(|tokens| *tokens <= input_limit) {
            self.best_fit = Some((self.count, tokens));
        } else {
            self.first_over = Some(self.count);
        }
        let Some((count, tokens)) = self.best_fit else {
            return SelectionStep::OverLimit;
        };
        if count == available || self.first_over.is_some_and(|over| over - count == 1) {
            return SelectionStep::Fit { count, tokens };
        }
        self.count = if let Some(over) = self.first_over {
            count + (over - count) / 2
        } else {
            count + count.max(1).min(available - count)
        };
        SelectionStep::MeasureAgain
    }
}
