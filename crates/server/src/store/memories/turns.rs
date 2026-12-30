//! Memories shown to the model, keyed by the opening message of each turn.

use super::{Store, USER};
use crate::{
    account::user::UserKey,
    protocol::{MemoryReference, TurnMemories},
};
use anyhow::Result;
use chrono::Utc;
use sqlx::{PgConnection, PgPool, Row};
use std::collections::HashMap;
use uuid::Uuid;

/// Flashmind creates the memories table after the application migrations.
pub(in crate::store) async fn init_turn_memories(pool: &PgPool) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('turn_memories_schema'))")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS turn_memories (
            message_id bigint NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
            memory_id text NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
            content_hash bytea NOT NULL,
            position bigint GENERATED ALWAYS AS IDENTITY,
            PRIMARY KEY (message_id, memory_id, content_hash)
         );
         CREATE INDEX IF NOT EXISTS turn_memories_memory ON turn_memories (memory_id);",
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// A resumed turn can add memories to those already shown. Never copy their text.
pub(in crate::store) async fn save_turn_memories(
    tx: &mut PgConnection,
    message: i64,
    memories: &[(String, [u8; 32])],
) -> Result<()> {
    let (ids, hashes): (Vec<_>, Vec<_>) = memories
        .iter()
        .map(|(id, hash)| (id.as_str(), hash.as_slice()))
        .unzip();

    sqlx::query(
        "INSERT INTO turn_memories (message_id, memory_id, content_hash)
         SELECT $1, m.id, r.hash
         FROM unnest($2::text[], $3::bytea[]) WITH ORDINALITY AS r(id, hash, position)
         JOIN memories m ON m.id = r.id
         ORDER BY r.position
         FOR KEY SHARE OF m
         ON CONFLICT DO NOTHING",
    )
    .bind(message)
    .bind(ids)
    .bind(hashes)
    .execute(tx)
    .await?;
    Ok(())
}

impl Store {
    /// The caller checks session ownership. Resolve only the user's unchanged memories.
    pub(crate) async fn session_memories(
        &self,
        user: &UserKey,
        chat: Uuid,
    ) -> Result<Vec<TurnMemories>> {
        let rows = sqlx::query(
            "SELECT floor(extract(epoch FROM msg.sent_at) * 1000)::bigint AS message,
                    m.id, left(m.content, 160) AS content
             FROM messages msg
             JOIN turn_memories t ON t.message_id = msg.id
             JOIN memories m ON m.id = t.memory_id
             JOIN memory_meta u ON u.memory_id = m.id AND u.key = $2 AND u.value = $3
             WHERE msg.chat_id = $1 AND NOT msg.copied
               AND (m.expires_at IS NULL OR m.expires_at > $4)
               AND sha256(convert_to(m.content, 'UTF8')) = t.content_hash
             ORDER BY msg.id, t.position",
        )
        .bind(chat)
        .bind(USER)
        .bind(user.as_ref())
        .bind(Utc::now().timestamp())
        .fetch_all(&self.pool)
        .await?;
        let mut turns: Vec<TurnMemories> = Vec::new();

        for row in rows {
            let message = row.try_get("message")?;
            let memory = MemoryReference {
                id: row.try_get("id")?,
                content: row.try_get("content")?,
            };

            match turns.last_mut() {
                Some(last) if last.message == message => last.memories.push(memory),
                _ => turns.push(TurnMemories {
                    message,
                    memories: vec![memory],
                }),
            }
        }

        Ok(turns)
    }

    /// How many turns recalled each of `ids`, `0` when omitted from the returned map.
    pub(crate) async fn recall_counts(&self, ids: &[String]) -> Result<HashMap<String, u64>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }

        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT memory_id, count(*)::bigint
             FROM turn_memories
             WHERE memory_id = ANY($1)
             GROUP BY memory_id",
        )
        .bind(ids)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, n)| (id, u64::try_from(n).unwrap_or(0)))
            .collect())
    }
}
