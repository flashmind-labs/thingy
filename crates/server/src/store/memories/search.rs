//! Finding memories: by meaning (search, similar and closest), by time, and the few each turn reads.

use super::{
    super::Store, AT, CATEGORY, CLOSEST_CANDIDATES, CORE, SCOPE, Scope, Scored, USER, VALID_FROM,
    VALID_UNTIL, row_from, time_text,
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
        Ok(self
            .close_memories(user, text, scope, threshold)
            .await?
            .into_iter()
            .next())
    }

    /// The user's memories in `scope` scoring at least `threshold` against `text`, closest first.
    pub(crate) async fn close_memories(
        &self,
        user: &UserKey,
        text: &str,
        scope: &Scope,
        threshold: f32,
    ) -> Result<Vec<Scored>> {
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
            .filter(|found| found.row.scope == *scope)
            .collect())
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
        let query = sqlx::query(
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
        .bind(Utc::now().timestamp());
        let mut found = self.read_rows(query).await?;
        found.sort_by_key(|row| std::cmp::Reverse(row.at));
        found.truncate(limit);
        Ok(found)
    }

    /// The user's memories among `ids`, in no order; ids that are gone or someone else's are left out.
    pub(crate) async fn memories_by_ids(
        &self,
        user: &UserKey,
        ids: &[String],
    ) -> Result<Vec<MemoryRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let query = sqlx::query(
            "SELECT m.id, m.content, array_agg(mm.key) AS keys, array_agg(mm.value) AS vals
             FROM memories m
             JOIN memory_meta mm ON mm.memory_id = m.id
             WHERE m.id = ANY($3)
               AND m.id IN (SELECT memory_id FROM memory_meta WHERE key = $1 AND value = $2)
               AND (m.expires_at IS NULL OR m.expires_at > $4)
             GROUP BY m.id, m.content",
        )
        .bind(USER)
        .bind(user.as_ref())
        .bind(ids)
        .bind(Utc::now().timestamp());
        self.read_rows(query).await
    }

    /// The user's memories that may be in the profile: those in it, and those with days.
    /// The profile is built every turn, so this reads far fewer rows than `memory_rows`.
    pub(crate) async fn profile_rows(&self, user: &UserKey) -> Result<Vec<MemoryRow>> {
        let query = sqlx::query(
            "SELECT m.id, m.content, array_agg(mm.key) AS keys, array_agg(mm.value) AS vals
             FROM memories m
             JOIN memory_meta mm ON mm.memory_id = m.id
             WHERE m.id IN (SELECT memory_id FROM memory_meta WHERE key = $1 AND value = $2)
               AND m.id IN (SELECT memory_id FROM memory_meta WHERE key IN ($3, $4, $5))
               AND (m.expires_at IS NULL OR m.expires_at > $6)
             GROUP BY m.id, m.content",
        )
        .bind(USER)
        .bind(user.as_ref())
        .bind(CORE)
        .bind(VALID_FROM)
        .bind(VALID_UNTIL)
        .bind(Utc::now().timestamp());
        let mut rows = self.read_rows(query).await?;
        rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(rows)
    }

    /// The user's memories whose text contains `text`, ignoring case, most recently changed first.
    pub(crate) async fn memories_containing(
        &self,
        user: &UserKey,
        text: &str,
    ) -> Result<Vec<MemoryRow>> {
        let query = sqlx::query(
            "SELECT m.id, m.content, array_agg(mm.key) AS keys, array_agg(mm.value) AS vals
             FROM memories m
             JOIN memory_meta mm ON mm.memory_id = m.id
             WHERE m.id IN (SELECT memory_id FROM memory_meta WHERE key = $1 AND value = $2)
               AND strpos(lower(m.content), lower($3)) > 0
               AND (m.expires_at IS NULL OR m.expires_at > $4)
             GROUP BY m.id, m.content",
        )
        .bind(USER)
        .bind(user.as_ref())
        .bind(text)
        .bind(Utc::now().timestamp());
        let mut rows = self.read_rows(query).await?;
        rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(rows)
    }

    /// Rows of a query giving `id`, `content` and the metadata as `keys` and `vals`.
    async fn read_rows(
        &self,
        query: sqlx::query::Query<'_, sqlx::Postgres, sqlx::postgres::PgArguments>,
    ) -> Result<Vec<MemoryRow>> {
        let rows = query.fetch_all(&self.pool).await?;
        let mut found = Vec::with_capacity(rows.len());

        for row in rows {
            let keys: Vec<String> = row.try_get("keys")?;
            let values: Vec<String> = row.try_get("vals")?;
            let meta: Vec<(String, String)> = keys.into_iter().zip(values).collect();
            found.push(row_from(row.try_get("id")?, row.try_get("content")?, &meta));
        }

        Ok(found)
    }
}
