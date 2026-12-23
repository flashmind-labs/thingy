//! Which new stretches of a chat are worth a watcher's model call.

use crate::store::{StoredBody, StoredMessage};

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
