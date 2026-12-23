//! Which new stretches of a chat are worth a watcher's model call.

use crate::{
    app::MEMORY_WORTH,
    store::{StoredBody, StoredMessage},
};
use chrono::{DateTime, Utc};

/// Tool calls a stretch needs before the skills watcher reads it.
pub(super) const MIN_TOOL_CALLS: usize = 3;

/// Whether Thingy made at least [`MIN_TOOL_CALLS`] tool calls in `messages`.
pub(super) fn busy(messages: &[StoredMessage]) -> bool {
    let calls = messages
        .iter()
        .filter(|message| matches!(message.body, StoredBody::Tool { .. }))
        .count();
    calls >= MIN_TOOL_CALLS
}

/// Whether the user said something in `messages` that the memory keeper, which read up to
/// `kept`, has not read and nothing scored as not worth remembering.
pub(super) fn unkept(messages: &[StoredMessage], kept: Option<DateTime<Utc>>) -> bool {
    messages.iter().any(|message| match &message.body {
        StoredBody::User { turn, .. } => {
            kept.is_none_or(|kept| message.sent_at >= kept)
                && turn.memory_score.is_none_or(|score| score >= MEMORY_WORTH)
        }
        _ => false,
    })
}

#[cfg(test)]
#[path = "../../tests/memory_watchers_gate.rs"]
mod tests;
