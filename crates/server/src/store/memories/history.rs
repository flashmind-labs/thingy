//! Superseded memory versions, owned via `history_of` (not `user`) so lookups never see them; capped by age and `MAX_VERSIONS`.
//! A memory marked no longer true becomes its own history entry, with the reason and no expiry.

use super::{CORE, Fact, Meta, USER, meta::parse_time, meta_map, now_text, row_from};
use crate::{
    account::user::UserKey,
    protocol::MemoryVersion,
    store::format_time,
    store::{MemoryRow, Store},
};
use anyhow::Result;
use chrono::{Duration, Utc};
use flashmind::memory::MemoryRecord;

/// The owner of a superseded entry, in place of `user`.
pub(super) const HISTORY_OF: &str = "history_of";
/// The id of the memory that replaced an entry.
const SUPERSEDED_BY: &str = "superseded_by";
/// `YYYY-MM-DD HH:MM:SS` in UTC of when an entry was replaced.
const SUPERSEDED_AT: &str = "superseded_at";
/// Why a memory was marked no longer true, on the entry it became.
const FORGOTTEN: &str = "forgotten";
/// Why a newer version replaced an entry, when the memory keeper said.
const REPLACED_BECAUSE: &str = "replaced_because";
/// Most history entries one listing returns.
const MAX_LISTED: usize = 1000;
/// How long a superseded entry is kept.
const HISTORY_KEPT_DAYS: i64 = 180;
/// Most superseded entries kept per memory; older ones go first.
const MAX_VERSIONS: usize = 5;
/// Longest reason kept with a forgotten memory, in characters.
const MAX_REASON_CHARS: usize = 300;

/// An earlier version of a memory.
#[derive(Debug)]
pub struct Superseded {
    /// The memory as it was, its id the entry's own.
    pub row: MemoryRow,
    /// `YYYY-MM-DD HH:MM:SS` in UTC of when it was replaced.
    pub superseded_at: String,
    /// Why it was marked no longer true; `None` when a newer version replaced it.
    pub forgotten: Option<String>,
    /// Why a newer version replaced it, when that was said.
    pub reason: Option<String>,
    /// The id of the memory it is history of: the one that replaced it, or its own when forgotten.
    pub superseded_by: String,
}

impl From<Superseded> for MemoryVersion {
    fn from(version: Superseded) -> Self {
        let forgotten = version.forgotten.is_some();
        MemoryVersion {
            memory_id: version.superseded_by,
            at: Some(format_time(version.row.at)),
            kind: Some(version.row.kind.to_string()),
            replaced_at: parse_time(&version.superseded_at).map(format_time),
            reason: version.forgotten.or(version.reason),
            forgotten,
            id: version.row.id,
            content: version.row.content,
        }
    }
}

fn history_expiry() -> i64 {
    (Utc::now() + Duration::days(HISTORY_KEPT_DAYS)).timestamp()
}

/// Metadata of `row` as history superseded by `by`, with no owner or profile flag.
fn history_pairs(
    user: &UserKey,
    row: &MemoryRow,
    by: &str,
    superseded_at: &str,
) -> Vec<(&'static str, String)> {
    let mut pairs: Vec<(&'static str, String)> = Meta::of(user, row, &row.updated_at)
        .pairs()
        .into_iter()
        .filter(|(key, _)| *key != USER && *key != CORE)
        .collect();
    pairs.push((HISTORY_OF, user.as_ref().to_owned()));
    pairs.push((SUPERSEDED_BY, by.to_owned()));
    pairs.push((SUPERSEDED_AT, superseded_at.to_owned()));
    pairs
}

fn superseded_from(record: MemoryRecord) -> Superseded {
    let meta = meta_map(&record.meta);
    let superseded_at = meta.get(SUPERSEDED_AT).unwrap_or(&"").to_string();
    let forgotten = meta.get(FORGOTTEN).map(|reason| reason.to_string());
    let reason = meta.get(REPLACED_BECAUSE).map(|reason| reason.to_string());
    let superseded_by = meta.get(SUPERSEDED_BY).unwrap_or(&"").to_string();
    Superseded {
        row: MemoryRow::from(record),
        superseded_at,
        forgotten,
        reason,
        superseded_by,
    }
}

/// Whether a fact changes what a memory says, its text or its days.
fn changes(row: &MemoryRow, fact: &Fact<'_>) -> bool {
    row.content != fact.content || fact.valid.is_some_and(|valid| valid != row.valid)
}

impl Store {
    /// `update_memory` that keeps the old text as history, with `reason` when given; returns whether
    /// the memory exists.
    pub(crate) async fn replace_memory(
        &self,
        user: &UserKey,
        id: &str,
        fact: Fact<'_>,
        reason: Option<&str>,
    ) -> Result<bool> {
        self.embedding_for(user, async {
            let Some(before) = self.revise(user, id, fact.clone()).await? else {
                return Ok(false);
            };

            if changes(&before, &fact) {
                self.supersede_because(user, &before, id, reason).await?;
            }

            Ok(true)
        })
        .await
    }

    /// Keeps `row` as it was, superseded by the memory `by`.
    pub(super) async fn supersede(&self, user: &UserKey, row: &MemoryRow, by: &str) -> Result<()> {
        self.supersede_because(user, row, by, None).await
    }

    /// `supersede`, keeping why when `reason` says.
    async fn supersede_because(
        &self,
        user: &UserKey,
        row: &MemoryRow,
        by: &str,
        reason: Option<&str>,
    ) -> Result<()> {
        let mut pairs = history_pairs(user, row, by, &now_text());

        if let Some(reason) = reason.map(str::trim).filter(|reason| !reason.is_empty()) {
            pairs.push((
                REPLACED_BECAUSE,
                reason.chars().take(MAX_REASON_CHARS).collect(),
            ));
        }

        if let Some(space) = self.memory_space(user).await? {
            let mut builder = space.store.store(&row.content).expires_at(history_expiry());

            for (key, value) in pairs {
                builder = builder.meta(key, &value);
            }

            builder.await?;
        } else {
            self.insert_raw_memory(&row.content, Some(history_expiry()), &pairs)
                .await?;
        }

        self.trim_history(user, by).await
    }

    /// Turns memory `id`, covered by `by`, into history of `by` with its own history; returns whether it existed.
    pub(crate) async fn retire_memory(&self, user: &UserKey, id: &str, by: &str) -> Result<bool> {
        let Some(record) = self.owned_memory(user, id).await? else {
            return Ok(false);
        };
        let now = now_text();
        let row = MemoryRow::from(record);
        self.relink(user, &row, by, &now).await?;

        for earlier in self.history_records(user, id).await? {
            let superseded_at = meta_map(&earlier.meta)
                .get(SUPERSEDED_AT)
                .unwrap_or(&now.as_str())
                .to_string();
            let row = row_from(earlier.id, earlier.content, &earlier.meta);
            self.relink(user, &row, by, &superseded_at).await?;
        }

        self.trim_history(user, by).await?;
        Ok(true)
    }

    /// Marks memory `id` no longer true, keeping it and its versions as its own history; returns whether it existed.
    pub(crate) async fn retract_memory(
        &self,
        user: &UserKey,
        id: &str,
        reason: &str,
    ) -> Result<bool> {
        let Some(record) = self.owned_memory(user, id).await? else {
            return Ok(false);
        };
        let row = MemoryRow::from(record);
        let mut pairs = history_pairs(user, &row, id, &now_text());
        pairs.push((
            FORGOTTEN,
            reason.trim().chars().take(MAX_REASON_CHARS).collect(),
        ));
        let pairs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.memories
            .any()
            .update(&row.id, None, Some(&pairs), Some(None))
            .await?;
        Ok(true)
    }

    /// Rewrites the metadata of the record `row` so it is history of `by`.
    async fn relink(
        &self,
        user: &UserKey,
        row: &MemoryRow,
        by: &str,
        superseded_at: &str,
    ) -> Result<()> {
        let pairs = history_pairs(user, row, by, superseded_at);
        let pairs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.memories
            .any()
            .update(&row.id, None, Some(&pairs), Some(Some(history_expiry())))
            .await?;
        Ok(())
    }

    async fn history_records(&self, user: &UserKey, id: &str) -> Result<Vec<MemoryRecord>> {
        Ok(self
            .memories
            .any()
            .records()
            .filter(HISTORY_OF, user.as_ref())
            .filter(SUPERSEDED_BY, id)
            .limit(MAX_VERSIONS * 4)
            .await?)
    }

    /// The earlier versions of the user's memory `id`, newest first.
    pub(crate) async fn memory_history(&self, user: &UserKey, id: &str) -> Result<Vec<Superseded>> {
        let mut history: Vec<Superseded> = self
            .history_records(user, id)
            .await?
            .into_iter()
            .map(superseded_from)
            .collect();
        history.sort_by(|a, b| b.superseded_at.cmp(&a.superseded_at));
        Ok(history)
    }

    /// Every earlier version and forgotten memory of the user, newest first.
    pub(crate) async fn all_memory_history(&self, user: &UserKey) -> Result<Vec<Superseded>> {
        let mut history: Vec<Superseded> = self
            .memories
            .any()
            .records()
            .filter(HISTORY_OF, user.as_ref())
            .limit(MAX_LISTED)
            .await?
            .into_iter()
            .map(superseded_from)
            .collect();
        history.sort_by(|a, b| b.superseded_at.cmp(&a.superseded_at));
        Ok(history)
    }

    /// Deletes all but the newest `MAX_VERSIONS` entries of `id`.
    async fn trim_history(&self, user: &UserKey, id: &str) -> Result<()> {
        for old in self
            .memory_history(user, id)
            .await?
            .into_iter()
            .skip(MAX_VERSIONS)
        {
            self.memories.any().delete(&old.row.id).await?;
        }

        Ok(())
    }

    /// Deletes the history of the user's memory `id`.
    pub(super) async fn forget_history(&self, user: &UserKey, id: &str) -> Result<()> {
        self.memories
            .any()
            .delete_matching(&[(HISTORY_OF, user.as_ref()), (SUPERSEDED_BY, id)])
            .await?;
        Ok(())
    }

    /// Deletes all of a user's memory history; returns the entry count.
    pub(super) async fn forget_all_history(&self, user: &UserKey) -> Result<usize> {
        Ok(self
            .memories
            .any()
            .delete_matching(&[(HISTORY_OF, user.as_ref())])
            .await?)
    }
}
