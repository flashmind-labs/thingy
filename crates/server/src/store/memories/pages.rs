//! Reading many of a user's memories, however many there are: the ids first, then the rows in
//! pages, so nothing written meanwhile makes a page skip one.

use super::{CATEGORY, SCOPE, Scope, UPDATED, USER, VALID_UNTIL};
use crate::{
    account::user::UserKey,
    store::{MEMORY_CATEGORIES, MemoryRow, Store},
};
use anyhow::Result;
use chrono::{DateTime, NaiveDate, Utc};
use std::collections::HashMap;

/// Memories one query reads.
const PAGE: usize = 1000;

/// Which of a user's memories to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pick {
    All,
    /// All but records of what happened, which curation leaves alone.
    Curated,
    /// About the user themselves, without what happened once.
    Lasting,
    /// Logs no summary covers yet.
    UnmergedLogs,
    /// In no category, or in one that is gone.
    Unfiled,
}

impl Pick {
    /// The condition on memory `m`; `$4` is the categories there are.
    fn condition(self) -> &'static str {
        match self {
            Self::All => "true",
            Self::Curated => {
                "NOT EXISTS (SELECT FROM memory_meta x WHERE x.memory_id = m.id AND x.key = 'kind'
                     AND x.value IN ('event', 'action', 'decision', 'summary'))"
            }
            Self::Lasting => {
                "NOT EXISTS (SELECT FROM memory_meta x WHERE x.memory_id = m.id
                     AND ((x.key = 'kind' AND x.value IN ('event', 'action'))
                       OR (x.key = 'scope' AND x.value <> '')))"
            }
            Self::UnmergedLogs => {
                "EXISTS (SELECT FROM memory_meta x WHERE x.memory_id = m.id
                     AND x.key = 'kind' AND x.value = 'action')
                 AND NOT EXISTS (SELECT FROM memory_meta x WHERE x.memory_id = m.id
                     AND x.key = 'merged_into')"
            }
            Self::Unfiled => {
                "NOT EXISTS (SELECT FROM memory_meta x WHERE x.memory_id = m.id
                     AND x.key = 'category' AND x.value = ANY($4))"
            }
        }
    }
}

impl Store {
    /// The user's memories in `pick`, most recently changed first.
    pub(crate) async fn memory_rows(&self, user: &UserKey, pick: Pick) -> Result<Vec<MemoryRow>> {
        let ids: Vec<String> = sqlx::query_scalar(&format!(
            "SELECT m.id FROM memories m
             LEFT JOIN memory_meta c ON c.memory_id = m.id AND c.key = $3
             WHERE m.id IN (SELECT memory_id FROM memory_meta WHERE key = $1 AND value = $2)
               AND {}
             ORDER BY c.value DESC NULLS LAST, m.created_at DESC, m.id",
            pick.condition()
        ))
        .bind(USER)
        .bind(user.as_ref())
        .bind(UPDATED)
        .bind(MEMORY_CATEGORIES)
        .fetch_all(&self.pool)
        .await?;
        self.rows_in_order(user, &ids).await
    }

    /// The user's `limit` most recently changed memories that are not over on `today`, in
    /// `category` and `scope` when given.
    pub(crate) async fn newest_memories(
        &self,
        user: &UserKey,
        today: NaiveDate,
        category: Option<&str>,
        scope: Option<&Scope>,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT m.id FROM memories m
             LEFT JOIN memory_meta c ON c.memory_id = m.id AND c.key = $3
             LEFT JOIN memory_meta l ON l.memory_id = m.id AND l.key = $4
             LEFT JOIN memory_meta g ON g.memory_id = m.id AND g.key = $5
             LEFT JOIN memory_meta s ON s.memory_id = m.id AND s.key = $6
             WHERE m.id IN (SELECT memory_id FROM memory_meta WHERE key = $1 AND value = $2)
               AND (m.expires_at IS NULL OR m.expires_at > $11)
               AND (l.value IS NULL OR l.value >= $7)
               AND ($8::text IS NULL OR g.value = $8)
               AND ($9::text IS NULL OR coalesce(s.value, '') = $9)
             ORDER BY c.value DESC NULLS LAST, m.created_at DESC, m.id
             LIMIT $10",
        )
        .bind(USER)
        .bind(user.as_ref())
        .bind(UPDATED)
        .bind(VALID_UNTIL)
        .bind(CATEGORY)
        .bind(SCOPE)
        .bind(today.to_string())
        .bind(category)
        .bind(scope.map(|scope| scope.stored().unwrap_or_default()))
        .bind(i64::try_from(limit)?)
        .bind(Utc::now().timestamp())
        .fetch_all(&self.pool)
        .await?;
        self.rows_in_order(user, &ids).await
    }

    /// When each of the user's memories in `pick` last changed, without reading their text.
    pub(crate) async fn memory_changes(
        &self,
        user: &UserKey,
        pick: Pick,
    ) -> Result<Vec<Option<DateTime<Utc>>>> {
        let changed: Vec<Option<String>> = sqlx::query_scalar(&format!(
            "SELECT c.value FROM memories m
             LEFT JOIN memory_meta c ON c.memory_id = m.id AND c.key = $3
             WHERE m.id IN (SELECT memory_id FROM memory_meta WHERE key = $1 AND value = $2)
               AND {}",
            pick.condition()
        ))
        .bind(USER)
        .bind(user.as_ref())
        .bind(UPDATED)
        .bind(MEMORY_CATEGORIES)
        .fetch_all(&self.pool)
        .await?;
        Ok(changed
            .into_iter()
            .map(|at| super::meta::parse_time(&at?))
            .collect())
    }

    /// The memories `ids` that are still the user's, in the order of `ids`.
    async fn rows_in_order(&self, user: &UserKey, ids: &[String]) -> Result<Vec<MemoryRow>> {
        let mut rows = Vec::with_capacity(ids.len());

        for page in ids.chunks(PAGE) {
            let mut found: HashMap<String, MemoryRow> = self
                .memories_by_ids(user, page)
                .await?
                .into_iter()
                .map(|row| (row.id.clone(), row))
                .collect();
            rows.extend(page.iter().filter_map(|id| found.remove(id)));
        }

        Ok(rows)
    }
}
