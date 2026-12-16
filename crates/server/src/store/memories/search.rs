//! Finding memories by meaning: search, similar and closest.

use super::{
    super::Store, AT, CATEGORY, CLOSEST_CANDIDATES, SCOPE, Scope, Scored, USER, row_from, time_text,
};
use crate::{account::user::UserKey, store::MemoryRow};
use anyhow::Result;
use chrono::{DateTime, Utc};
use sqlx::Row;

impl Store {
    /// The user's memories best matching `query` by meaning and words, in `scope` when given.
    /// User-scoped memories have no scope key, so extra rows are read and filtered.
    pub(crate) async fn search_memories(
        &self,
        user: &UserKey,
        query: &str,
        category: Option<&str>,
        scope: Option<&Scope>,
        limit: usize,
    ) -> Result<Vec<Scored>> {
        let stored = scope.and_then(Scope::stored);
        let read = if scope == Some(&Scope::User) {
            limit * 3
        } else {
            limit
        };
        let mut search = self
            .memories
            .search(query)
            .filter(USER, user.as_ref())
            .limit(read);
        if let Some(category) = category {
            search = search.filter(CATEGORY, category);
        }

        if let Some(stored) = &stored {
            search = search.filter(SCOPE, stored);
        }

        Ok(search
            .await?
            .into_iter()
            .filter_map(|result| Scored::try_from(result).ok())
            .filter(|found| scope.is_none_or(|scope| found.row.scope == *scope))
            .take(limit)
            .collect())
    }

    /// Vector-only candidates for automatic recall, scoped to one user.
    pub(crate) async fn similar_memories(
        &self,
        user: &UserKey,
        query: &str,
        threshold: f32,
        limit: usize,
    ) -> Result<Vec<Scored>> {
        Ok(self
            .memories
            .similar(query)
            .filter(USER, user.as_ref())
            .threshold(threshold)
            .limit(limit)
            .await?
            .into_iter()
            .filter_map(|result| Scored::try_from(result).ok())
            .collect())
    }

    /// The user's memory in `scope` closest to `text` scoring at least `threshold`, with its score.
    pub(crate) async fn closest_memory(
        &self,
        user: &UserKey,
        text: &str,
        scope: &Scope,
        threshold: f32,
    ) -> Result<Option<Scored>> {
        let mut similar = self
            .memories
            .similar(text)
            .filter(USER, user.as_ref())
            .threshold(threshold)
            .limit(CLOSEST_CANDIDATES);
        let stored = scope.stored();

        if let Some(stored) = &stored {
            similar = similar.filter(SCOPE, stored);
        }

        Ok(similar
            .await?
            .into_iter()
            .filter_map(|result| Scored::try_from(result).ok())
            .find(|found| found.row.scope == *scope))
    }

    /// The user's memories that happened in `from..to`, newest first, at most `limit`.
    /// `at` is metadata text that sorts like the time, so the range is read in SQL.
    pub(crate) async fn memories_between(
        &self,
        user: &UserKey,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        let rows = sqlx::query(
            "SELECT m.id, m.content, array_agg(mm.key) AS keys, array_agg(mm.value) AS vals
             FROM memories m
             JOIN memory_meta mm ON mm.memory_id = m.id
             WHERE m.id IN (
                 SELECT a.memory_id FROM memory_meta a
                 JOIN memory_meta u ON u.memory_id = a.memory_id AND u.key = $1 AND u.value = $2
                 WHERE a.key = $3 AND a.value >= $4 AND a.value < $5
             )
               AND (m.expires_at IS NULL OR m.expires_at > $6)
             GROUP BY m.id, m.content",
        )
        .bind(USER)
        .bind(user.as_ref())
        .bind(AT)
        .bind(time_text(from))
        .bind(time_text(to))
        .bind(Utc::now().timestamp())
        .fetch_all(&self.pool)
        .await?;
        let mut found = Vec::with_capacity(rows.len());

        for row in rows {
            let keys: Vec<String> = row.try_get("keys")?;
            let values: Vec<String> = row.try_get("vals")?;
            let meta: Vec<(String, String)> = keys.into_iter().zip(values).collect();
            found.push(row_from(row.try_get("id")?, row.try_get("content")?, &meta));
        }

        found.sort_by_key(|row| std::cmp::Reverse(row.at));
        found.truncate(limit);
        Ok(found)
    }
}
