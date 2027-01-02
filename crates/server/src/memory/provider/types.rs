//! Capability flags, turn sync payloads, recall queries, and typed errors for memory providers.

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use uuid::Uuid;

use crate::{
    protocol::{MemoryBackendKind, RecallSensitivity},
    store::{MemoryRow, time_text},
};

/// What makes two memory texts of one scope the same memory: case, spacing and a final period
/// do not count.
pub(crate) fn match_key(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    words.trim_end_matches('.').to_lowercase()
}

/// Feature set supported by an active [`super::MemoryProvider`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryCapabilities {
    /// In-place text replacement (`UpdateMemory`, `memory` tool `update`, `replace_memory`, `retract_memory`).
    pub in_place_update: bool,
    /// Version history (`ListMemoryHistory`, `memory` tool `history`).
    pub version_history: bool,
    /// Temporal range queries and validity bounds (`from`, `to`, `valid_from`, `valid_until`).
    pub temporal_validity: bool,
    /// Structured provenance pointers (`refs` on `memory` tool `store`/`update`).
    pub structured_refs: bool,
    /// Category filing and category-filtered recall.
    pub categories: bool,
    /// Entity and relation graph, audit review, observations, and `MemoryImprovement` runs.
    pub entity_graph: bool,
    /// Local Postgres embedding model selection and background re-embedding moves.
    pub embedding_models: bool,
    /// Native Postgres background sweeps (filer, log merger, curator, profile sync, `MemoryWatcher`, mailbox learning).
    pub native_background_sweeps: bool,
    /// Post-turn synchronization (`memory_keeper` on native, `sync_turn` when `honcho_save_messages` is true).
    pub turn_sync: bool,
    /// A reasoned answer from the backend itself (`memory` tool `reflect`).
    pub reflect: bool,
}

impl MemoryCapabilities {
    /// Every capability enabled (used by the built-in native Postgres adapter).
    pub const NATIVE: Self = Self {
        in_place_update: true,
        version_history: true,
        temporal_validity: true,
        structured_refs: true,
        categories: true,
        entity_graph: true,
        embedding_models: true,
        native_background_sweeps: true,
        turn_sync: true,
        reflect: false,
    };

    /// Capability surface of the Hindsight adapter.
    pub const HINDSIGHT: Self = Self {
        in_place_update: true,
        version_history: true,
        temporal_validity: true,
        structured_refs: false,
        categories: true,
        entity_graph: false,
        embedding_models: false,
        native_background_sweeps: false,
        turn_sync: true,
        reflect: true,
    };

    /// Capability surface for Honcho v3, parameterized by whether completed turns upload messages.
    pub const fn honcho(save_messages: bool) -> Self {
        Self {
            in_place_update: false,
            version_history: false,
            temporal_validity: false,
            structured_refs: false,
            categories: false,
            entity_graph: false,
            embedding_models: false,
            native_background_sweeps: false,
            turn_sync: save_messages,
            reflect: false,
        }
    }
}

/// Error returned when a caller requests an operation the active backend does not support.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{operation} is not supported when the memory backend is {backend}")]
pub struct UnsupportedMemoryOperation {
    pub backend: MemoryBackendKind,
    pub operation: &'static str,
}

/// Classification of external memory backend failures so callers can separate permanent
/// credential loss from retryable network or upstream errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryBackendFailure {
    /// Missing, undecryptable, or upstream-rejected API credentials (HTTP 401 or 403).
    Credentials,
    /// Network timeout, connection error, conflict, rate limit, or upstream 5xx error.
    Unavailable,
    /// Invalid request parameters, unexpected payload, or exceeded workspace limit.
    Rejected,
}

/// Error returned when an external memory backend is misconfigured or rejects a request.
/// Never carries secrets or raw memory content.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct MemoryBackendError {
    pub backend: MemoryBackendKind,
    pub failure: MemoryBackendFailure,
    pub message: String,
}

impl MemoryBackendError {
    pub fn honcho(message: impl Into<String>) -> Self {
        Self::honcho_with(MemoryBackendFailure::Rejected, message)
    }

    pub fn honcho_credentials(message: impl Into<String>) -> Self {
        Self::honcho_with(MemoryBackendFailure::Credentials, message)
    }

    pub fn honcho_unavailable(message: impl Into<String>) -> Self {
        Self::honcho_with(MemoryBackendFailure::Unavailable, message)
    }

    pub fn honcho_with(failure: MemoryBackendFailure, message: impl Into<String>) -> Self {
        Self {
            backend: MemoryBackendKind::Honcho,
            failure,
            message: message.into(),
        }
    }

    /// True when the stored credential is missing, undecryptable, or rejected (`401`/`403`)
    /// so keeping it cannot authenticate future remote cleanup calls.
    pub fn is_credentials_rejected(&self) -> bool {
        self.failure == MemoryBackendFailure::Credentials
    }

    /// True when remote wipe cannot succeed with the stored credentials or URL (missing/revoked key,
    /// invalid URL, or private/loopback address blocked by SSRF policy).
    pub fn is_permanent_for_wipe(&self) -> bool {
        matches!(
            self.failure,
            MemoryBackendFailure::Credentials | MemoryBackendFailure::Rejected
        )
    }
}

/// Parameters for synchronous current-turn automatic memory recall (`prefetch`).
pub struct PrefetchQuery<'a> {
    pub message: &'a str,
    pub with_context: &'a str,
    pub span: Option<(DateTime<Utc>, DateTime<Utc>)>,
    pub chat: Option<Uuid>,
    pub compacted: Option<DateTime<Utc>>,
    pub has_prior_turns: bool,
    pub sensitivity: RecallSensitivity,
    pub today: NaiveDate,
    pub zone: Tz,
}

impl PrefetchQuery<'_> {
    /// Returns true when `row` originated in this chat after its latest compaction and is already in transcript view.
    pub fn echoes(&self, row: &MemoryRow) -> bool {
        let Some(chat) = self.chat else {
            return false;
        };

        let from_here = row
            .origin
            .as_ref()
            .and_then(|origin| origin.chat(row.source))
            == Some(chat);

        from_here
            && self
                .compacted
                .is_none_or(|compacted| row.updated_at.as_str() >= time_text(compacted).as_str())
    }
}

/// Speaker role for post-turn message synchronization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnSyncRole {
    User,
    Assistant,
}

/// One redacted plain-text message in a completed chat turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnSyncMessage {
    pub role: TurnSyncRole,
    pub content: String,
    pub created_at: DateTime<Utc>,
}

/// Completed chat turn messages passed to `MemoryProvider::sync_turn`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnSync {
    pub chat: Uuid,
    pub messages: Vec<TurnSyncMessage>,
}

/// Standalone greetings and short acknowledgments that carry no recall subject on the first turn of a chat.
/// Adapted from Hermes `agent/memory_provider.py` (`is_trivial_prompt`), applied only when a chat has no prior turns
/// so follow-up replies such as "yes" still recall using prior turn context.
const TRIVIAL_PROMPTS: &[&str] = &[
    "ack",
    "awesome",
    "bye",
    "cool",
    "gm",
    "gn",
    "goodbye",
    "got it",
    "great",
    "hello",
    "hey",
    "hi",
    "k",
    "kk",
    "lgtm",
    "makes sense",
    "nah",
    "nice",
    "no",
    "nope",
    "ok",
    "okay",
    "ping",
    "sounds good",
    "sup",
    "sure",
    "test",
    "thank you",
    "thanks",
    "thx",
    "ty",
    "understood",
    "yeah",
    "yep",
    "yes",
    "yo",
];

/// Returns true when `text` is a standalone greeting or acknowledgment with no topic to query externally.
pub fn is_trivial_prompt(text: &str) -> bool {
    let trimmed = text.trim().trim_end_matches(['.', '!', '?', ',']).trim();

    if trimmed.is_empty() || trimmed.len() > 32 {
        return trimmed.is_empty();
    }

    let normalized: String = trimmed
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();

    TRIVIAL_PROMPTS.binary_search(&normalized.as_str()).is_ok()
}
