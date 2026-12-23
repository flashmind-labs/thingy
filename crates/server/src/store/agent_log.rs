//! What background agents changed, kept for a week. `detail` is the user's
//! own data and never reaches the server's log.

use super::{Store, chats::SESSION_TITLE};
use crate::protocol::{AgentAction, AgentLogEntry, AgentLogPage, AgentName};
use anyhow::Result;
use sqlx::Row;
use uuid::Uuid;

/// Days an entry is kept.
const KEPT_DAYS: i32 = 7;
/// Entries one page gives.
const PAGE: usize = 50;
/// Characters of what changed that are kept.
const MAX_DETAIL: usize = 300;

/// One change to keep.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Noted<'a> {
    pub agent: AgentName,
    pub action: AgentAction,
    pub chat: Option<Uuid>,
    pub detail: Option<&'a str>,
}

impl Store {
    /// Keeps a change made for `user`. Call it once the change is written; a
    /// failure to keep it is logged and does not undo the change.
    pub(crate) async fn note(&self, user: &str, noted: Noted<'_>) {
        if let Err(error) = self.add_agent_log(user, noted).await {
            let action: &str = noted.action.into();
            log::warn!("unable to keep an agent log entry: {error}; action={action}");
        }
    }

    async fn add_agent_log(&self, user: &str, noted: Noted<'_>) -> Result<()> {
        let detail = noted
            .detail
            .map(|text| text.chars().take(MAX_DETAIL).collect::<String>());
        sqlx::query(
            "INSERT INTO agent_log (user_id, agent, action, chat_id, detail)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(user)
        .bind(Into::<&'static str>::into(noted.agent))
        .bind(Into::<&'static str>::into(noted.action))
        .bind(noted.chat)
        .bind(detail)
        .execute(&self.pool)
        .await?;

        sqlx::query(
            "DELETE FROM agent_log
             WHERE user_id = $1 AND created_at <= now() - make_interval(days => $2)",
        )
        .bind(user)
        .bind(KEPT_DAYS)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// The changes made for `user`, newest first, older than the entry `before`.
    pub(crate) async fn agent_log(&self, user: &str, before: Option<i64>) -> Result<AgentLogPage> {
        let limit = i64::try_from(PAGE)? + 1;
        let rows = sqlx::query(&format!(
            "SELECT l.id, (EXTRACT(EPOCH FROM l.created_at) * 1000)::bigint AS at_ms,
                 l.agent, l.action, l.chat_id, l.detail, c.id AS found,
                 CASE WHEN c.id IS NOT NULL THEN {SESSION_TITLE} END AS title
             FROM agent_log l
             LEFT JOIN (chats c JOIN chat_members m ON m.chat_id = c.id AND m.user_id = $1)
                 ON c.id = l.chat_id AND c.kind = 'session'
             WHERE l.user_id = $1 AND ($2::bigint IS NULL OR l.id < $2)
                 AND l.created_at > now() - make_interval(days => $3)
             ORDER BY l.id DESC LIMIT $4"
        ))
        .bind(user)
        .bind(before)
        .bind(KEPT_DAYS)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        let mut entries = Vec::with_capacity(rows.len().min(PAGE));

        for row in rows.iter().take(PAGE) {
            let chat: Option<Uuid> = row.try_get("chat_id")?;
            let found: Option<Uuid> = row.try_get("found")?;
            entries.push(AgentLogEntry {
                id: row.try_get("id")?,
                at_ms: row.try_get("at_ms")?,
                agent: row
                    .try_get::<String, _>("agent")?
                    .parse()
                    .unwrap_or(AgentName::Unknown),
                action: row
                    .try_get::<String, _>("action")?
                    .parse()
                    .unwrap_or(AgentAction::Unknown),
                chat_id: found,
                chat_title: row.try_get("title")?,
                chat_deleted: chat.is_some() && found.is_none(),
                detail: row.try_get("detail")?,
            });
        }

        let next = (rows.len() > PAGE)
            .then(|| entries.last().map(|entry| entry.id))
            .flatten();

        Ok(AgentLogPage { entries, next })
    }
}

#[cfg(test)]
#[path = "../tests/store_agent_log.rs"]
mod tests;
