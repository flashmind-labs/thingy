//! The model and thinking level a user picked for one chat.

use super::Store;
use crate::{account::user::UserKey, protocol::ChatPick};
use anyhow::Result;
use sqlx::PgConnection;
use uuid::Uuid;

/// Keeps `pick` for `user`'s session `chat`; `false` when they have no such session.
pub(super) async fn save_pick(
    tx: &mut PgConnection,
    user: &str,
    chat: Uuid,
    pick: &ChatPick,
) -> Result<bool> {
    let saved = sqlx::query(
        "UPDATE chat_members m SET model_pick = $3, thinking_pick = $4 FROM chats c
         WHERE c.id = m.chat_id AND c.kind = 'session' AND m.chat_id = $1 AND m.user_id = $2",
    )
    .bind(chat)
    .bind(user)
    .bind(&pick.model)
    .bind(pick.thinking.map(|level| level.to_string()))
    .execute(tx)
    .await?
    .rows_affected();
    Ok(saved > 0)
}

impl Store {
    /// What `user` picked for `chat`; `None` when they have no such session.
    pub(crate) async fn chat_pick(&self, user: &UserKey, chat: Uuid) -> Result<Option<ChatPick>> {
        let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT m.model_pick, m.thinking_pick FROM chat_members m
             JOIN chats c ON c.id = m.chat_id
             WHERE c.kind = 'session' AND m.chat_id = $1 AND m.user_id = $2",
        )
        .bind(chat)
        .bind(user.as_ref())
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(model, thinking)| ChatPick {
            model,
            // A level this server does not know is no pick.
            thinking: thinking.and_then(|level| level.parse().ok()),
        }))
    }

    /// Keeps `pick` for `chat`; `false` when `user` has no such session.
    pub(crate) async fn set_chat_pick(
        &self,
        user: &UserKey,
        chat: Uuid,
        pick: &ChatPick,
    ) -> Result<bool> {
        let mut connection = self.pool.acquire().await?;
        save_pick(&mut connection, user.as_ref(), chat, pick).await
    }
}
