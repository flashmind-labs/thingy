//! The user's custom bots.

use super::User;
use crate::store::{BotRow, NewBot, UpdateBot};
use anyhow::Result;
use uuid::Uuid;

impl User {
    /// All bots owned by the user, ordered by name.
    pub async fn list_bots(&self) -> Result<Vec<BotRow>> {
        self.store.list_bots(&self.key).await
    }

    /// Fetches one bot owned by the user by id.
    pub async fn get_bot(&self, id: &str) -> Result<Option<BotRow>> {
        self.store.get_bot(&self.key, id).await
    }

    /// Looks up a bot owned by the user by id or case-insensitive name.
    pub async fn find_bot(&self, query: &str) -> Result<Option<BotRow>> {
        self.store.find_bot(&self.key, query).await
    }

    /// Returns the bot attached to `chat`, if any.
    pub async fn chat_bot(&self, chat: Uuid) -> Result<Option<BotRow>> {
        self.store.chat_bot(&self.key, chat).await
    }

    /// Creates a new custom bot.
    pub async fn create_bot(&self, new: NewBot<'_>) -> Result<BotRow> {
        self.store.create_bot(&self.key, new).await
    }

    /// Updates an existing custom bot.
    pub async fn update_bot(&self, id: &str, patch: UpdateBot<'_>) -> Result<Option<BotRow>> {
        self.store.update_bot(&self.key, id, patch).await
    }

    /// Deletes a custom bot.
    pub async fn delete_bot(&self, id: &str) -> Result<bool> {
        let deleted = self.store.delete_bot(&self.key, id).await?;

        if deleted {
            self.changed("");
        }

        Ok(deleted)
    }

    pub(crate) async fn save_bot_memory(&self, bot: &str, topic: &str, note: &str) -> Result<bool> {
        // Apply one key at a time so concurrent threads can update different topics.
        let result = sqlx::query(
            "UPDATE bots SET memories = CASE WHEN $4::text = '' THEN memories - $3::text
             ELSE memories || jsonb_build_object($3::text, $4::text) END
             WHERE user_id = $1 AND id = $2 AND ($4 = '' OR
             length((memories || jsonb_build_object($3::text, $4::text))::text) <= 4000)",
        )
        .bind(self.id())
        .bind(bot)
        .bind(topic)
        .bind(note)
        .execute(self.store.pool())
        .await?;

        Ok(result.rows_affected() == 1)
    }
}
