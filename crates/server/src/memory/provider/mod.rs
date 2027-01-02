//! Runtime-selectable per-user memory provider abstraction.
//!
//! `MemoryProvider` is the single memory backend trait in `thingy-server`
//! (`flashmind_types::MemoryProvider` was removed upstream before `flashmind-types 0.9`
//! because `flashmind-core` never invoked it).
//!
//! Design notes adapted from Hermes Agent (`agent/memory_provider.py`, `prefetch.py`):
//! - Synchronous current-turn `prefetch` keeps recalled memories aligned with the active turn
//!   instead of injecting 1-turn-stale background recall.
//! - `is_trivial_prompt` skips external HTTP recall on standalone greetings and acknowledgments
//!   when a chat has no prior exchange, while multi-turn follow-ups still recall with context.
//! - `sync_turn` runs post-turn off the reply critical path, serializes per chat behind the
//!   compaction watermark, redacts secrets before egress, and skips untrusted shared chats.
//! - Every provider exposes explicit [`MemoryCapabilities`] so unsupported routes and tool actions
//!   are disabled or rejected cleanly instead of failing silently or writing to another backend.

mod native;
mod types;

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use uuid::Uuid;

use crate::{
    memory::memories::{Hit, Remembered},
    protocol::{EmbeddingSettings, MemoryBackendKind},
    store::{Fact, MemoryRow, Scope, Scored, Superseded},
};

pub use native::NativeMemoryProvider;
pub(crate) use types::match_key;
pub use types::{
    MemoryBackendError, MemoryBackendFailure, MemoryCapabilities, PrefetchQuery, TurnSync,
    TurnSyncMessage, TurnSyncRole, UnsupportedMemoryOperation, is_trivial_prompt,
};

/// Pluggable per-user memory backend.
#[async_trait]
pub trait MemoryProvider: Send + Sync {
    /// Wire kind of this memory backend.
    fn kind(&self) -> MemoryBackendKind;

    /// Capabilities supported by this backend instance.
    fn capabilities(&self) -> MemoryCapabilities;

    /// Recalls memories for automatic injection into a chat turn's prompt context.
    async fn prefetch(&self, query: &PrefetchQuery<'_>) -> Result<Vec<Scored>>;

    /// Builds the background user memory profile block (prefixed with `PROFILE_HEADER`), if any.
    async fn memory_profile(&self, today: NaiveDate) -> Result<Option<String>>;

    /// Newest user-scoped memory naming spoken languages (`"speaks ..."`), if any.
    async fn remembered_languages(&self, today: NaiveDate) -> Result<Option<String>>;

    /// Synchronizes a completed chat turn's messages after the reply finishes.
    async fn sync_turn(&self, turn: &TurnSync) -> Result<()>;

    /// Stores a new memory fact and returns its identifier.
    async fn store_fact(&self, fact: Fact<'_>) -> Result<String>;

    /// Stores a batch of memory facts, using bulk upload endpoints when available.
    async fn store_facts_batch(&self, facts: Vec<Fact<'_>>) -> Result<Vec<String>> {
        let mut ids = Vec::with_capacity(facts.len());
        for fact in facts {
            ids.push(self.store_fact(fact).await?);
        }
        Ok(ids)
    }

    /// Stores a memory fact, deduplicating when supported by the backend.
    async fn remember_fact(&self, fact: Fact<'_>) -> Result<Remembered>;

    /// Searches or lists memories within an optional category and scope.
    async fn search(
        &self,
        query: &str,
        category: Option<&str>,
        scope: Option<&Scope>,
        limit: usize,
        include_ended: bool,
        today: NaiveDate,
    ) -> Result<Vec<Hit>>;

    /// Lists all active memories owned by the user, newest first.
    async fn list_rows(&self) -> Result<Vec<MemoryRow>>;

    /// Looks up the subset of `ids` that still exist for this user.
    async fn memories_by_ids(&self, ids: &[String]) -> Result<Vec<MemoryRow>>;

    /// Deletes one memory by id; returns `false` when no such memory exists for this user.
    async fn forget(&self, id: &str) -> Result<bool>;

    /// Deletes all memories owned by this user and returns how many were removed.
    async fn forget_all(&self) -> Result<u64>;

    /// Deletes all remote workspace/account state when a removed server member's data is wiped.
    async fn delete_account(&self) -> Result<()>;

    /// Deletes external session transcripts and session-linked conclusions when chats or turns are deleted.
    async fn forget_chat_sessions(&self, _chats: &[Uuid]) -> Result<()> {
        Ok(())
    }

    /// Replaces a memory's text in place from the Memories UI.
    async fn edit_fact(&self, _id: &str, _content: &str, _category: Option<&str>) -> Result<bool> {
        Err(UnsupportedMemoryOperation {
            backend: self.kind(),
            operation: "in-place memory editing",
        }
        .into())
    }

    /// Replaces a memory while recording its previous version in history. Returns the id the
    /// memory has now, which a backend may change, or `None` when `_id` does not exist.
    async fn replace_fact(
        &self,
        _id: &str,
        _fact: Fact<'_>,
        _reason: Option<&str>,
    ) -> Result<Option<String>> {
        Err(UnsupportedMemoryOperation {
            backend: self.kind(),
            operation: "in-place memory replacement",
        }
        .into())
    }

    /// Marks a memory no longer true while keeping it in version history.
    async fn retract_fact(&self, _id: &str, _reason: &str) -> Result<bool> {
        Err(UnsupportedMemoryOperation {
            backend: self.kind(),
            operation: "memory retraction with history",
        }
        .into())
    }

    /// Lists memories whose timestamp or validity intersects `from..to`.
    async fn memories_between(
        &self,
        _from: DateTime<Utc>,
        _to: DateTime<Utc>,
        _zone: Tz,
        _limit: usize,
    ) -> Result<Vec<Hit>> {
        Err(UnsupportedMemoryOperation {
            backend: self.kind(),
            operation: "temporal range recall",
        }
        .into())
    }

    /// Lists earlier versions of one memory.
    async fn memory_history(&self, _id: &str) -> Result<Vec<Superseded>> {
        Err(UnsupportedMemoryOperation {
            backend: self.kind(),
            operation: "memory version history",
        }
        .into())
    }

    /// Lists every earlier version and retracted memory of the user.
    async fn all_memory_history(&self) -> Result<Vec<Superseded>> {
        Err(UnsupportedMemoryOperation {
            backend: self.kind(),
            operation: "memory version history",
        }
        .into())
    }

    /// Answers a question by reasoning over the memories.
    async fn reflect(&self, _question: &str) -> Result<String> {
        Err(UnsupportedMemoryOperation {
            backend: self.kind(),
            operation: "reflection over memories",
        }
        .into())
    }

    /// Reads local Postgres vector embedding model choices and active move progress.
    async fn embedding_settings(&self) -> Result<EmbeddingSettings> {
        Err(UnsupportedMemoryOperation {
            backend: self.kind(),
            operation: "embedding model selection",
        }
        .into())
    }

    /// Switches the local Postgres vector embedding model.
    async fn set_embedding_model(&self, _model: Option<&str>) -> Result<()> {
        Err(UnsupportedMemoryOperation {
            backend: self.kind(),
            operation: "embedding model selection",
        }
        .into())
    }

    /// Retries a failed local Postgres embedding migration.
    async fn retry_embedding_move(&self) -> Result<()> {
        Err(UnsupportedMemoryOperation {
            backend: self.kind(),
            operation: "embedding model migration",
        }
        .into())
    }

    /// Re-embeds all local Postgres memories.
    async fn reembed_memories(&self) -> Result<()> {
        Err(UnsupportedMemoryOperation {
            backend: self.kind(),
            operation: "memory re-embedding",
        }
        .into())
    }
}
