//! Memories in a flashmind `MemoryStore`, filtered by the `user` metadata key on every call, each with a `Scope`.

mod meta;
mod scope;
pub(crate) use meta::time_text;
use meta::{Meta, expiry, meta_map, now_text, owned_by, row_from};
pub use scope::Scope;

mod graph;
mod improvements;
pub(crate) use improvements::Improvement;
mod search;
pub(super) use graph::init_graph;
pub(crate) use graph::{Candidates, ObservationWrite};
mod spaces;
pub(crate) use spaces::{Moved, Spaces};

mod curation;
mod history;

pub use history::Superseded;

use super::{
    MEMORY_CATEGORIES, MemoryKind, MemoryRef, MemoryRow, Origin, Store, UNFILED, Validity,
    format_date, format_time, merge_refs, pg_text,
};
use crate::memory::memories::embeddings::{Embedder, Embedders, EmbeddingModel, Style, Thresholds};
use crate::{
    account::user::UserKey,
    protocol::{Memory, MemorySource},
};
use anyhow::{Result, bail};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use flashmind::memory::{EmbeddingProvider, MemoryRecord};
use sqlx::PgPool;
use std::collections::HashSet;
use std::sync::Arc;
use uuid::Uuid;

/// Memories whose days are over are kept this long, then deleted.
const ENDED_KEPT_DAYS: u64 = 30;
/// Most memories read for one user at once.
pub(crate) const MAX_ROWS: usize = 10_000;

const USER: &str = "user";
const CATEGORY: &str = "category";
const SOURCE: &str = "source";
const VALID_FROM: &str = "valid_from";
const VALID_UNTIL: &str = "valid_until";
const ORIGIN: &str = "origin";
/// Set to `1` on a memory in the profile.
const CORE: &str = "core";
const QUOTE: &str = "quote";
/// Longest quote kept with a memory, in characters.
const MAX_QUOTE_CHARS: usize = 200;
/// `YYYY-MM-DD HH:MM:SS` in UTC of the last change.
const UPDATED: &str = "updated";
/// `YYYY-MM-DD HH:MM:SS` in UTC of when it happened or was said.
const AT: &str = "at";
/// `MemoryKind`, snake case.
const KIND: &str = "kind";
/// The id of the summary a log was merged into.
const MERGED_INTO: &str = "merged_into";
/// JSON array of `MemoryRef`s related to this memory.
const REFS: &str = "refs";
/// `Scope::stored`; missing for a memory about the user.
const SCOPE: &str = "scope";
/// How many close memories are read to find the closest in one scope.
const CLOSEST_CANDIDATES: usize = 8;
/// Longest project or account name in a scope.
const MAX_SCOPE_NAME: usize = 100;

/// A fact to store or to replace a memory's text with.
#[derive(Clone)]
pub struct Fact<'a> {
    pub content: &'a str,
    /// `None` keeps the current category, or leaves a new memory unfiled.
    pub category: Option<&'a str>,
    pub source: MemorySource,
    /// `None` keeps the current days on an update, or leaves a new memory open.
    pub valid: Option<Validity>,
    /// `None` keeps the current origin on an update.
    pub origin: Option<Origin>,
    /// `None` keeps the scope on update, or means the user on create.
    pub scope: Option<Scope>,
    /// When it happened or was said; `None` keeps it on update, or means now on create.
    pub at: Option<DateTime<Utc>>,
    /// `None` keeps the kind on update, or means a fact on create.
    pub kind: Option<MemoryKind>,
    /// Related references to attach (or merge on update).
    pub refs: Vec<MemoryRef>,
}

/// A memory found by a search, with its relevance in the model searched.
pub struct Scored {
    pub row: MemoryRow,
    pub score: f32,
    /// The model the score is in, whose thresholds it is compared with.
    pub model: &'static EmbeddingModel,
}

fn check_memory(content: &str) -> Result<()> {
    if content.trim().is_empty() || content.chars().count() > 4000 {
        bail!("memory content length out of range");
    }

    Ok(())
}

fn validate_category(category: Option<&str>) -> Result<String> {
    let cat = category.unwrap_or(UNFILED);
    if cat == UNFILED || MEMORY_CATEGORIES.contains(&cat) {
        Ok(cat.to_owned())
    } else {
        bail!(
            "invalid category '{}', must be one of: {}",
            cat,
            MEMORY_CATEGORIES.join(", ")
        );
    }
}

/// The word embedder's model for tests, with the cuts tuned on text-embedding-3-small.
#[doc(hidden)]
pub const WORDS: EmbeddingModel = EmbeddingModel {
    id: "test/words",
    label: "Words",
    dimensions: 64,
    usd_per_million: 0.0,
    thresholds: Thresholds {
        recall: 0.35,
        duplicate: 0.88,
        near: 0.748,
        related: 0.6,
        recallable: 0.22,
    },
    batches: true,
    style: Style::Plain,
    reads_pdf: false,
};

/// `WORDS` half as wide under another name, so tests can move memories between them.
#[doc(hidden)]
pub const WORDS_32: EmbeddingModel = EmbeddingModel {
    id: "test/words-32",
    label: "Words 32",
    dimensions: 32,
    ..WORDS
};

impl WordEmbedder {
    /// A word embedder for each of `models`, `default` the server's default and legacy model.
    #[doc(hidden)]
    pub fn embedders(
        default: &'static EmbeddingModel,
        models: &[&'static EmbeddingModel],
    ) -> Embedders {
        Embedders {
            models: models
                .iter()
                .map(|&model| Embedder {
                    model,
                    provider: Arc::new(WordEmbedder { model }),
                    pages: None,
                    direct: false,
                })
                .collect(),
            default,
            legacy: default,
        }
    }
}

/// Hashed bag-of-words embedder so tests get meaning-like closeness offline,
/// with `model` as its vectors' label.
#[doc(hidden)]
pub struct WordEmbedder {
    pub model: &'static EmbeddingModel,
}

#[async_trait]
impl EmbeddingProvider for WordEmbedder {
    async fn embed(&self, text: &str) -> flashmind::memory::Result<Vec<f32>> {
        let dimensions = self.dimensions();
        let mut vector = vec![0.0f32; dimensions];

        for word in text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() >= 3)
        {
            let hash = word
                .to_lowercase()
                .bytes()
                .fold(5381u32, |h, b| h.wrapping_mul(33) ^ u32::from(b));
            vector[hash as usize % dimensions] += 1.0;
        }

        let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt().max(1.0);
        Ok(vector.into_iter().map(|x| x / norm).collect())
    }

    fn dimensions(&self) -> usize {
        self.model.dimensions as usize
    }

    fn name(&self) -> &str {
        "words"
    }

    fn model(&self) -> &str {
        self.model.id
    }
}

impl Store {
    /// Stores a new memory and returns its id.
    pub(crate) async fn add_memory(&self, user: &UserKey, fact: Fact<'_>) -> Result<String> {
        self.embedding_for(user, async {
            check_memory(fact.content)?;
            let category = validate_category(fact.category)?;
            let valid = fact.valid.unwrap_or_default();
            let updated = now_text();
            let scope = fact.scope.unwrap_or_default();
            let kind = fact.kind.unwrap_or_default();
            let meta = Meta {
                user: user.as_ref(),
                category: &category,
                source: fact.source,
                valid,
                origin: fact.origin.as_ref(),
                core: false,
                updated: &updated,
                scope: &scope,
                at: fact.at.unwrap_or_else(Utc::now),
                kind,
                merged_into: None,
                refs: &fact.refs,
            };
            let content = pg_text(fact.content);
            let expires_at = expiry(&valid, kind);
            let pairs = meta.pairs();

            self.insert_memory(user, &content, expires_at, &pairs).await
        })
        .await
    }

    /// Inserts a memory, embedded when the server can embed.
    async fn insert_memory(
        &self,
        user: &UserKey,
        content: &str,
        expires_at: Option<i64>,
        pairs: &[(&str, String)],
    ) -> Result<String> {
        let Some(space) = self.memory_space(user).await? else {
            return self.insert_raw_memory(content, expires_at, pairs).await;
        };
        let mut builder = space.store.store(content).expires_at_opt(expires_at);

        for (key, value) in pairs {
            builder = builder.meta(key, value);
        }

        Ok(builder.await?)
    }

    /// Inserts a memory without an embedding vector when no embedding provider
    /// is configured yet. Once an embedder is enabled, `heal_vectors` embeds it.
    async fn insert_raw_memory(
        &self,
        content: &str,
        expires_at: Option<i64>,
        pairs: &[(&str, String)],
    ) -> Result<String> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().timestamp();
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO memories (id, content, created_at, expires_at) VALUES ($1, $2, $3, $4)",
        )
        .bind(&id)
        .bind(content)
        .bind(now)
        .bind(expires_at)
        .execute(&mut *tx)
        .await?;

        for (key, value) in pairs {
            sqlx::query("INSERT INTO memory_meta (memory_id, key, value) VALUES ($1, $2, $3)")
                .bind(&id)
                .bind(*key)
                .bind(value)
                .execute(&mut *tx)
                .await?;
        }

        tx.commit().await?;
        Ok(id)
    }

    /// Updates a memory's text, expiry, and metadata without re-embedding it.
    async fn update_raw_memory(
        &self,
        id: &str,
        content: &str,
        expires_at: Option<i64>,
        pairs: &[(&str, &str)],
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE memories SET content = $2, expires_at = $3 WHERE id = $1")
            .bind(id)
            .bind(content)
            .bind(expires_at)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM memory_meta WHERE memory_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;

        for (key, value) in pairs {
            sqlx::query("INSERT INTO memory_meta (memory_id, key, value) VALUES ($1, $2, $3)")
                .bind(id)
                .bind(*key)
                .bind(*value)
                .execute(&mut *tx)
                .await?;
        }

        sqlx::query("DELETE FROM memory_vectors WHERE memory_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// The user's memory with this id, if it is theirs.
    async fn owned_memory(&self, user: &UserKey, id: &str) -> Result<Option<MemoryRecord>> {
        Ok(self
            .memories
            .any()
            .get(id)
            .await?
            .filter(|record| owned_by(record, user)))
    }

    /// Rewrites a memory the user owns; returns it as it was, `None` when missing.
    async fn rewrite(
        &self,
        user: &UserKey,
        id: &str,
        content: &str,
        change: impl FnOnce(&mut MemoryRow),
    ) -> Result<Option<MemoryRow>> {
        check_memory(content)?;
        let Some(record) = self.owned_memory(user, id).await? else {
            return Ok(None);
        };
        let before = MemoryRow::from(record);
        let mut row = before.clone();
        change(&mut row);
        let updated = now_text();
        let pairs = Meta::of(user, &row, &updated).pairs();
        let pairs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        // New text keeps only the vector of the model it is embedded with
        // here; a move under way embeds it again.
        let text = pg_text(content);
        let expires_at = expiry(&row.valid, row.kind);

        if let Some(space) = self.memory_space(user).await? {
            space
                .store
                .update(&row.id, Some(&text), Some(&pairs), Some(expires_at))
                .await?;
        } else {
            self.update_raw_memory(&row.id, &text, expires_at, &pairs)
                .await?;
        }
        Ok(Some(before))
    }

    /// Replaces a memory's text (and days when given); a stated memory stays stated. Returns whether it exists.
    pub(crate) async fn update_memory(
        &self,
        user: &UserKey,
        id: &str,
        fact: Fact<'_>,
    ) -> Result<bool> {
        self.embedding_for(user, async {
            Ok(self.revise(user, id, fact).await?.is_some())
        })
        .await
    }

    /// `update_memory` that returns the memory as it was.
    async fn revise(&self, user: &UserKey, id: &str, fact: Fact<'_>) -> Result<Option<MemoryRow>> {
        let category = fact
            .category
            .map(|c| validate_category(Some(c)))
            .transpose()?;
        self.rewrite(user, id, fact.content, |row| {
            if let Some(category) = category {
                row.category = category;
            }
            if row.source != (MemorySource::User {}) {
                row.source = fact.source;
            }
            if let Some(valid) = fact.valid {
                row.valid = valid;
            }
            if let Some(origin) = fact.origin {
                if let Some(previous) = row.origin.as_ref()
                    && previous.reference != origin.reference
                    && let Some(prev_ref) = previous.to_memory_ref(row.source)
                {
                    row.refs = merge_refs(&row.refs, &[prev_ref]);
                }
                row.origin = Some(origin);
            }
            if !fact.refs.is_empty() {
                row.refs = merge_refs(&row.refs, &fact.refs);
            }
            if let Some(scope) = fact.scope {
                row.scope = scope;
            }
            if let Some(at) = fact.at {
                row.at = at;
            }
            if let Some(kind) = fact.kind {
                row.kind = kind;
            }
        })
        .await
    }

    /// The user's edit from Memories: replaces text (and category), marks it stated, and keeps the old text as history.
    pub(crate) async fn edit_memory(
        &self,
        user: &UserKey,
        id: &str,
        content: &str,
        category: Option<&str>,
    ) -> Result<bool> {
        self.embedding_for(user, async {
            let category = category.map(|c| validate_category(Some(c))).transpose()?;
            let before = self
                .rewrite(user, id, content, |row| {
                    row.source = MemorySource::User {};
                    if let Some(category) = category {
                        row.category = category;
                    }
                })
                .await?;
            let Some(before) = before else {
                return Ok(false);
            };

            if before.content != content {
                self.supersede(user, &before, id, None).await?;
            }

            Ok(true)
        })
        .await
    }

    /// Every memory of a user, most recently changed first.
    pub(crate) async fn memory_rows(&self, user: &UserKey) -> Result<Vec<MemoryRow>> {
        let records = self
            .memories
            .any()
            .records()
            .filter(USER, user.as_ref())
            .limit(MAX_ROWS)
            .await?;
        let mut rows: Vec<MemoryRow> = records.into_iter().map(MemoryRow::from).collect();
        rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(rows)
    }

    /// Marks the log `id` merged into the summary `by`, keeping its change date; returns whether it changed.
    pub(crate) async fn set_merged(&self, user: &UserKey, id: &str, by: &str) -> Result<bool> {
        self.retag(user, id, |row| row.merged_into = Some(by.to_owned()))
            .await
    }

    /// Files a memory as `kind`, which happened at `at`, keeping its text and change date; returns
    /// whether it changed. What happened once leaves the profile, and an event stands on its own
    /// instead of in a summary.
    pub(crate) async fn set_kind(
        &self,
        user: &UserKey,
        id: &str,
        kind: MemoryKind,
        at: DateTime<Utc>,
    ) -> Result<bool> {
        self.retag(user, id, |row| {
            row.kind = kind;
            row.at = at;
            row.core &= !kind.is_record();

            if !kind.is_log() {
                row.merged_into = None;
            }
        })
        .await
    }

    /// Puts a memory in or out of the profile, keeping its change date; returns whether it changed.
    pub(crate) async fn set_core(&self, user: &UserKey, id: &str, core: bool) -> Result<bool> {
        self.retag(user, id, |row| row.core = core).await
    }

    /// Recategorizes a memory, keeping its change date; returns whether it changed.
    pub(crate) async fn set_category(
        &self,
        user: &UserKey,
        id: &str,
        category: &str,
    ) -> Result<bool> {
        let category = validate_category(Some(category))?;
        self.retag(user, id, |row| row.category = category).await
    }

    /// Changes a memory's metadata only; returns whether anything changed.
    async fn retag(
        &self,
        user: &UserKey,
        id: &str,
        change: impl FnOnce(&mut MemoryRow),
    ) -> Result<bool> {
        let Some(record) = self.owned_memory(user, id).await? else {
            return Ok(false);
        };
        let mut row = MemoryRow::from(record);
        let tags = |row: &MemoryRow| {
            (
                row.core,
                row.category.clone(),
                row.merged_into.clone(),
                row.kind,
                row.at,
            )
        };
        let before = tags(&row);
        change(&mut row);

        if tags(&row) == before {
            return Ok(false);
        }

        let pairs = Meta::of(user, &row, &row.updated_at).pairs();
        let pairs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.memories
            .any()
            .update(
                &row.id,
                None,
                Some(&pairs),
                Some(expiry(&row.valid, row.kind)),
            )
            .await?;
        Ok(true)
    }

    pub(crate) async fn forget(&self, user: &UserKey, id: &str) -> Result<bool> {
        let Some(record) = self.owned_memory(user, id).await? else {
            return Ok(false);
        };
        self.memories.any().delete(&record.id).await?;
        // Forgetting a memory forgets what it said before too.
        self.forget_history(user, &record.id).await?;
        Ok(true)
    }

    /// Deletes all of a user's memories and history; returns the memory count.
    pub(crate) async fn forget_all(&self, user: &UserKey) -> Result<u64> {
        let deleted = self
            .memories
            .any()
            .delete_matching(&[(USER, user.as_ref())])
            .await?;
        self.forget_all_history(user).await?;
        Ok(deleted as u64)
    }

    /// Every memory for the Memories screen, most recently changed first.
    /// A memory learned in a chat names it while the user still has it.
    pub(crate) async fn list_memories(&self, user: &UserKey) -> Result<Vec<Memory>> {
        let rows = self.memory_rows(user).await?;
        let chat_of = |row: &MemoryRow| {
            row.origin
                .as_ref()
                .and_then(|origin| origin.chat(row.source))
        };
        let mut chats: Vec<Uuid> = rows.iter().filter_map(chat_of).collect();
        chats.sort_unstable();
        chats.dedup();
        let kept: HashSet<Uuid> = self
            .chat_infos(user, &chats)
            .await?
            .into_iter()
            .map(|chat| chat.id)
            .collect();

        Ok(rows
            .into_iter()
            .map(|row| {
                let chat = chat_of(&row);
                Memory {
                    updated: row.updated().to_owned(),
                    id: row.id,
                    content: row.content,
                    category: row.category,
                    source: row.source,
                    valid_from: format_date(row.valid.from),
                    valid_until: format_date(row.valid.until),
                    quote: row.origin.and_then(|origin| origin.quote),
                    at: Some(format_time(row.at)),
                    kind: Some(row.kind.to_string()),
                    chat: chat.filter(|chat| kept.contains(chat)),
                    chat_deleted: chat.is_some_and(|chat| !kept.contains(&chat)),
                }
            })
            .collect())
    }

    /// Deletes memories whose days ended a while ago and returns how many.
    pub async fn purge_ended_memories(&self) -> Result<u64> {
        Ok(self.memories.any().delete_expired().await? as u64)
    }
}

/// Gives memories stored before `at` and `kind` existed their creation time and `fact`; a no-op once done.
/// Runs after the memory store makes its tables, which a new database has none of before.
pub(super) async fn backfill_times(pool: &PgPool) -> Result<()> {
    let mut tx = pool.begin().await?;
    let owned = "m.id IN (SELECT memory_id FROM memory_meta WHERE key IN ('user', 'history_of'))";
    let at = sqlx::query(&format!(
        "INSERT INTO memory_meta (memory_id, key, value)
         SELECT m.id, 'at', to_char(to_timestamp(m.created_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS')
         FROM memories m
         WHERE {owned}
           AND NOT EXISTS (SELECT 1 FROM memory_meta a WHERE a.memory_id = m.id AND a.key = 'at')"
    ))
    .execute(&mut *tx)
    .await?
    .rows_affected();
    sqlx::query(&format!(
        "INSERT INTO memory_meta (memory_id, key, value)
         SELECT m.id, 'kind', 'fact'
         FROM memories m
         WHERE {owned}
           AND NOT EXISTS (SELECT 1 FROM memory_meta k WHERE k.memory_id = m.id AND k.key = 'kind')"
    ))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    if at > 0 {
        log::info!("gave {at} older memories the time they were made");
    }

    Ok(())
}
