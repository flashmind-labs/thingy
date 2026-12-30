//! The unsent message draft a user typed in one chat.

use super::{Store, pg_text};
use crate::account::user::UserKey;
use anyhow::Result;
use uuid::Uuid;

impl Store {
    /// The unsent draft `user` keeps in `chat`; `None` when they have no such session.
    pub(crate) async fn chat_draft(&self, user: &UserKey, chat: Uuid) -> Result<Option<String>> {
        sqlx::query_scalar(
            "SELECT m.draft FROM chat_members m
             JOIN chats c ON c.id = m.chat_id
             WHERE c.kind = 'session' AND m.chat_id = $1 AND m.user_id = $2",
        )
        .bind(chat)
        .bind(user.as_ref())
        .fetch_optional(&self.pool)
        .await
        .map_err(Into::into)
    }

    /// Keeps `draft` for `chat`; `false` when `user` has no such session.
    pub(crate) async fn set_chat_draft(
        &self,
        user: &UserKey,
        chat: Uuid,
        draft: &str,
    ) -> Result<bool> {
        let saved = sqlx::query(
            "UPDATE chat_members m SET draft = $3 FROM chats c
             WHERE c.id = m.chat_id AND c.kind = 'session' AND m.chat_id = $1 AND m.user_id = $2",
        )
        .bind(chat)
        .bind(user.as_ref())
        .bind(pg_text(draft))
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(saved > 0)
    }
}
