//! Finding memories: by meaning (search, similar and closest), by time, and the few each turn reads.

use super::{
    super::Store, AT, CATEGORY, CLOSEST_CANDIDATES, CORE, SCOPE, Scope, Scored, USER, VALID_FROM,
    VALID_UNTIL, meta::scored, row_from, time_text,
};
use crate::{account::user::UserKey, memory::memories::embeddings::Cut, store::MemoryRow};
use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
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
        self.embedding_for(user, async {
            let Some(space) = self.memory_space(user).await? else {
                let model = self.default_embedding_model();
                let score = model.score(Cut::Recallable).max(0.5);
                let rows = self
                    .keyword_memories(user, query, limit.saturating_mul(3).max(10))
                    .await?;
                return Ok(rows
                    .into_iter()
                    .filter(|row| category.is_none_or(|cat| row.category == cat))
                    .filter(|row| scope.is_none_or(|scope| row.scope == *scope))
                    .take(limit)
                    .map(|row| Scored { row, score, model })
                    .collect());
            };
            let stored = scope.and_then(Scope::stored);
            let read = if scope == Some(&Scope::User) {
                limit * 3
            } else {
                limit
            };
            let mut search = space
                .store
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
                .filter_map(|result| scored(result, space.model))
                .filter(|found| scope.is_none_or(|scope| found.row.scope == *scope))
                .take(limit)
                .collect())
        })
        .await
    }

    /// Vector-only candidates for automatic recall, scoped to one user, scoring at least `floor`.
    pub(crate) async fn similar_memories(
        &self,
        user: &UserKey,
        query: &str,
        floor: f32,
        limit: usize,
    ) -> Result<(Option<super::graph::RecallVector>, Vec<Scored>)> {
        let Some(vector) = self.recall_vector(user, query).await? else {
            return Ok((None, Vec::new()));
        };
        let hits = self
            .ranked_memories(user, &vector, super::Candidates::Direct { floor }, limit)
            .await?;
        Ok((Some(vector), hits))
    }

    /// The user's memories sharing a rare word with `text`, best first, at most `limit`: a
    /// keyword search for names and exact terms that meaning alone misses. Stop words and words
    /// in more than one memory in 50 are left out, and each word counts by how rare it is (BM25's
    /// inverse document frequency).
    pub(crate) async fn keyword_memories(
        &self,
        user: &UserKey,
        text: &str,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        let ids: Vec<String> = sqlx::query_scalar(
            "WITH mine AS (
                 SELECT m.id, m.fts FROM memories m
                 WHERE m.id IN (SELECT memory_id FROM memory_meta WHERE key = $1 AND value = $2)
                   AND (m.expires_at IS NULL OR m.expires_at > $5)
             ),
             total AS (SELECT count(*)::float8 AS n FROM mine),
             terms AS (
                 SELECT DISTINCT word FROM regexp_split_to_table(lower($3), '[^[:alnum:]]+') AS word
                 WHERE length(word) >= 3
                   AND to_tsvector('english', word) <> ''::tsvector
                   AND to_tsvector('spanish', word) <> ''::tsvector
             ),
             rare AS (
                 SELECT t.word, count(m.id)::float8 AS df
                 FROM terms t JOIN mine m ON m.fts @@ to_tsquery('simple', quote_literal(t.word))
                 GROUP BY t.word
                 HAVING count(m.id) <= greatest(2, (SELECT n FROM total) / 50)
             )
             SELECT m.id FROM mine m
             JOIN rare r ON m.fts @@ to_tsquery('simple', quote_literal(r.word))
             GROUP BY m.id
             ORDER BY sum(ln(1 + ((SELECT n FROM total) - r.df + 0.5) / (r.df + 0.5))) DESC, m.id
             LIMIT $4",
        )
        .bind(USER)
        .bind(user.as_ref())
        .bind(text)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .bind(Utc::now().timestamp())
        .fetch_all(&self.pool)
        .await?;
        let mut rows = self.memories_by_ids(user, &ids).await?;
        rows.sort_by_key(|row| ids.iter().position(|id| *id == row.id));
        Ok(rows)
    }

    /// The user's memory in `scope` closest to `text` scoring at least `cut`, with its score.
    pub(crate) async fn closest_memory(
        &self,
        user: &UserKey,
        text: &str,
        scope: &Scope,
        cut: Cut,
    ) -> Result<Option<Scored>> {
        Ok(self
            .close_memories(user, text, scope, cut)
            .await?
            .into_iter()
            .next())
    }

    /// The user's memories in `scope` scoring at least `cut` against `text`, closest first.
    pub(crate) async fn close_memories(
        &self,
        user: &UserKey,
        text: &str,
        scope: &Scope,
        cut: Cut,
    ) -> Result<Vec<Scored>> {
        self.embedding_for(user, async {
            let Some(space) = self.memory_space(user).await? else {
                return Ok(Vec::new());
            };
            let mut similar = space
                .store
                .similar(text)
                .filter(USER, user.as_ref())
                .threshold(space.model.score(cut))
                .limit(CLOSEST_CANDIDATES);
            let stored = scope.stored();

            if let Some(stored) = &stored {
                similar = similar.filter(SCOPE, stored);
            }

            Ok(similar
                .await?
                .into_iter()
                .filter_map(|result| scored(result, space.model))
                .filter(|found| found.row.scope == *scope)
                .collect())
        })
        .await
    }

    /// The user's memories that happened or were said in `from..to`, or whose days in `zone` touch
    /// it, newest first, at most `limit`. With only a first or a last day, that day counts.
    /// `at` is metadata text that sorts like the time, so the range is read in SQL.
    pub(crate) async fn memories_between(
        &self,
        user: &UserKey,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        zone: Tz,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        let day = |at: DateTime<Utc>| at.with_timezone(&zone).date_naive().to_string();
        let query = sqlx::query(
            "SELECT m.id, m.content, array_agg(mm.key) AS keys, array_agg(mm.value) AS vals
             FROM memories m
             JOIN memory_meta mm ON mm.memory_id = m.id
             WHERE m.id IN (
                 SELECT u.memory_id FROM memory_meta u
                 LEFT JOIN memory_meta a ON a.memory_id = u.memory_id AND a.key = $3
                 LEFT JOIN memory_meta f ON f.memory_id = u.memory_id AND f.key = $7
                 LEFT JOIN memory_meta l ON l.memory_id = u.memory_id AND l.key = $8
                 WHERE u.key = $1 AND u.value = $2
                   AND ((a.value >= $4 AND a.value < $5)
                     OR (coalesce(f.value, l.value) <= $10 AND coalesce(l.value, f.value) >= $9))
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
        .bind(VALID_FROM)
        .bind(VALID_UNTIL)
        .bind(day(from))
        // `to` itself is out of the range.
        .bind(day(to - Duration::microseconds(1)));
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
