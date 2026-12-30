//! When curation last read each memory, and the memories closest to some, so a pass over part of
//! a scope reads what waited longest beside what may repeat it.

use super::Store;
use crate::account::user::UserKey;
use anyhow::Result;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use std::collections::HashMap;

/// Runs after the memory store makes its tables, which a new database has none of before.
pub(in crate::store) async fn init_checks(pool: &PgPool) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('memory_checks_schema'))")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS memory_checks (
            memory_id text PRIMARY KEY REFERENCES memories(id) ON DELETE CASCADE,
            checked_at timestamptz NOT NULL
         )",
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

impl Store {
    /// When curation last read each of the user's memories; one it never read is left out.
    pub(crate) async fn memory_checks(
        &self,
        user: &UserKey,
    ) -> Result<HashMap<String, DateTime<Utc>>> {
        let checks: Vec<(String, DateTime<Utc>)> = sqlx::query_as(
            "SELECT c.memory_id, c.checked_at FROM memory_checks c
             JOIN memory_meta u ON u.memory_id = c.memory_id AND u.key = 'user' AND u.value = $1",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        Ok(checks.into_iter().collect())
    }

    /// Marks those of `ids` that are still the user's as read by curation now.
    pub(crate) async fn mark_checked(&self, user: &UserKey, ids: &[&str]) -> Result<()> {
        sqlx::query(
            "INSERT INTO memory_checks (memory_id, checked_at)
             SELECT m.id, now() FROM memories m
             JOIN memory_meta u ON u.memory_id = m.id AND u.key = 'user' AND u.value = $1
             WHERE m.id = ANY($2)
             ON CONFLICT (memory_id) DO UPDATE SET checked_at = excluded.checked_at",
        )
        .bind(user.as_ref())
        .bind(ids)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The ids among `among` closest in meaning to one of `seeds`, closest first: at most `each`
    /// per seed. Reads the vectors already stored, so it embeds nothing.
    pub(crate) async fn closest_among(
        &self,
        user: &UserKey,
        seeds: &[&str],
        among: &[&str],
        each: usize,
    ) -> Result<Vec<String>> {
        let Some(space) = self.memory_space(user).await? else {
            return Ok(Vec::new());
        };
        // Normalizing also unpacks each vector once instead of once per seed.
        Ok(sqlx::query_scalar(
            "WITH mine AS MATERIALIZED (
                 SELECT v.memory_id, l2_normalize(v.embedding) AS embedding
                 FROM memory_vectors v
                 JOIN memory_meta u ON u.memory_id = v.memory_id AND u.key = 'user' AND u.value = $1
                 WHERE v.model = $2 AND v.memory_id = ANY($4)
             )
             SELECT near.memory_id FROM mine seed
             CROSS JOIN LATERAL (
                 SELECT other.memory_id, other.embedding <-> seed.embedding AS distance
                 FROM mine other WHERE other.memory_id <> seed.memory_id
                 ORDER BY distance, other.memory_id LIMIT $5
             ) near
             WHERE seed.memory_id = ANY($3)
             GROUP BY near.memory_id
             ORDER BY min(near.distance), near.memory_id",
        )
        .bind(user.as_ref())
        .bind(space.model.id)
        .bind(seeds)
        .bind(among)
        .bind(i64::try_from(each)?)
        .fetch_all(&self.pool)
        .await?)
    }
}
