//! Words the user marked in their chats.

use super::{Store, chats::SESSION_TITLE};
use crate::{
    account::user::UserKey,
    protocol::{AddHighlight, Highlight},
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use sqlx::{Row, postgres::PgRow};
use uuid::Uuid;

impl Store {
    /// The user's highlights, newest first.
    pub(crate) async fn highlights(&self, user: &UserKey) -> Result<Vec<Highlight>> {
        let rows = sqlx::query(&selected("ORDER BY h.created_at DESC, h.id"))
            .bind(user.as_ref())
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(highlight).collect()
    }

    /// Saves `new`; `None` when the user has no such chat, or it has no message of that time.
    pub(crate) async fn add_highlight(
        &self,
        user: &UserKey,
        new: &AddHighlight,
    ) -> Result<Option<Highlight>> {
        // Times are stored to the microsecond and asked for to the millisecond.
        sqlx::query(
            "INSERT INTO highlights (id, user_id, message_id, start, body, markdown)
             SELECT $1, $2, msg.id, $5, $6, $7
             FROM messages msg JOIN chat_members m ON m.chat_id = msg.chat_id AND m.user_id = $2
             WHERE msg.chat_id = $3 AND msg.sent_at >= $4
               AND msg.sent_at < $4 + interval '1 millisecond'
             ORDER BY msg.id LIMIT 1
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(new.id)
        .bind(user.as_ref())
        .bind(new.session_id)
        .bind(DateTime::from_timestamp_millis(new.at))
        .bind(i64::from(new.start))
        .bind(&new.text)
        .bind(&new.markdown)
        .execute(&self.pool)
        .await?;

        let row = sqlx::query(&selected("AND h.id = $2"))
            .bind(user.as_ref())
            .bind(new.id)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(highlight).transpose()
    }

    /// Removes one of the user's highlights, if it is still there.
    pub(crate) async fn remove_highlight(&self, user: &UserKey, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM highlights WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(user.as_ref())
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// Reads highlights of user `$1` as `highlight` takes them, narrowed or ordered by `rest`.
fn selected(rest: &str) -> String {
    format!(
        "SELECT h.id, c.id, {SESSION_TITLE}, msg.sent_at, h.start, h.body, h.markdown, h.created_at
         FROM highlights h JOIN messages msg ON msg.id = h.message_id
         JOIN chats c ON c.id = msg.chat_id
         WHERE h.user_id = $1 {rest}"
    )
}

fn highlight(row: &PgRow) -> Result<Highlight> {
    Ok(Highlight {
        id: row.try_get(0)?,
        session_id: row.try_get(1)?,
        title: row.try_get(2)?,
        at: row.try_get::<DateTime<Utc>, _>(3)?.timestamp_millis(),
        start: u32::try_from(row.try_get::<i64, _>(4)?)?,
        text: row.try_get(5)?,
        markdown: row.try_get(6)?,
        created_at: row.try_get::<DateTime<Utc>, _>(7)?.timestamp_millis(),
    })
}
