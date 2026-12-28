//! Shares of a chat's text that the user made, and the keys they saved.

use super::{Store, chats::SESSION_TITLE};
use crate::{account::user::UserKey, protocol::ShareState};
use anyhow::Result;
use chrono::{DateTime, Utc};
use iroh::EndpointId;
use sqlx::Row;
use uuid::Uuid;

/// A share to save.
pub(crate) struct NewShare<'a> {
    pub(crate) id: Uuid,
    pub(crate) chat: Uuid,
    pub(crate) title: &'a str,
    /// The encoded `SharedCopy`.
    pub(crate) copy: &'a [u8],
    pub(crate) secret_hash: &'a [u8],
    /// The one key that may fetch it; without one it waits for an approval.
    pub(crate) bound_key: Option<EndpointId>,
    pub(crate) expires_at: DateTime<Utc>,
}

/// A share the user made, without its text.
pub(crate) struct ShareRow {
    pub(crate) id: Uuid,
    pub(crate) chat: Uuid,
    pub(crate) title: String,
    pub(crate) state: ShareState,
    pub(crate) expires_at: DateTime<Utc>,
}

/// What `Store::cancel_chat_share` did.
pub(crate) enum CancelledShare {
    Cancelled,
    /// The other server has the copy already.
    Delivered,
    NotFound,
}

fn share_state(name: &str) -> ShareState {
    match name {
        "open" => ShareState::Open,
        "bound" => ShareState::Bound,
        "delivered" => ShareState::Delivered,
        "cancelled" => ShareState::Cancelled,
        "expired" => ShareState::Expired,
        _ => ShareState::Unknown,
    }
}

impl Store {
    /// The title of session `chat`; `None` when the user has no such session.
    pub(crate) async fn session_title(&self, user: &UserKey, chat: Uuid) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(&format!(
            "SELECT {SESSION_TITLE} FROM chats c JOIN chat_members m ON m.chat_id = c.id
             WHERE c.id = $1 AND c.kind = 'session' AND m.user_id = $2"
        ))
        .bind(chat)
        .bind(user.as_ref())
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Saves a share of a chat the caller has checked is the user's.
    pub(crate) async fn create_chat_share(
        &self,
        user: &UserKey,
        share: NewShare<'_>,
    ) -> Result<()> {
        let state = match share.bound_key {
            Some(_) => "bound",
            None => "open",
        };

        sqlx::query(
            "INSERT INTO chat_shares (id, user_id, chat_id, title, copy, secret_hash, state,
                 bound_key, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(share.id)
        .bind(user.as_ref())
        .bind(share.chat)
        .bind(share.title)
        .bind(share.copy)
        .bind(share.secret_hash)
        .bind(state)
        .bind(share.bound_key.map(|key| key.as_bytes().to_vec()))
        .bind(share.expires_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The shares the user made, newest first.
    pub(crate) async fn chat_shares(&self, user: &UserKey) -> Result<Vec<ShareRow>> {
        sqlx::query(
            "SELECT id, chat_id, title, expires_at,
                 CASE WHEN state IN ('open', 'bound') AND expires_at <= now() THEN 'expired'
                     ELSE state END AS state
             FROM chat_shares WHERE user_id = $1 ORDER BY created_at DESC, id",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|row| {
            Ok(ShareRow {
                id: row.try_get("id")?,
                chat: row.try_get("chat_id")?,
                title: row.try_get("title")?,
                state: share_state(row.try_get("state")?),
                expires_at: row.try_get("expires_at")?,
            })
        })
        .collect()
    }

    /// Cancels the user's share `id` and drops the requests waiting on it.
    pub(crate) async fn cancel_chat_share(
        &self,
        user: &UserKey,
        id: Uuid,
    ) -> Result<CancelledShare> {
        let mut tx = self.pool.begin().await?;
        let state: Option<String> = sqlx::query_scalar(
            "SELECT state FROM chat_shares WHERE id = $1 AND user_id = $2 FOR UPDATE",
        )
        .bind(id)
        .bind(user.as_ref())
        .fetch_optional(&mut *tx)
        .await?;

        match state.as_deref().map(share_state) {
            None => return Ok(CancelledShare::NotFound),
            Some(ShareState::Delivered) => return Ok(CancelledShare::Delivered),
            Some(_) => {}
        }

        sqlx::query("UPDATE chat_shares SET state = 'cancelled' WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM chat_share_requests WHERE share_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(CancelledShare::Cancelled)
    }

    /// The key the user saved as person `id`.
    pub(crate) async fn share_person_key(
        &self,
        user: &UserKey,
        id: Uuid,
    ) -> Result<Option<EndpointId>> {
        let key: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT key FROM share_people WHERE id = $1 AND user_id = $2")
                .bind(id)
                .bind(user.as_ref())
                .fetch_optional(&self.pool)
                .await?;
        key.map(|key| Ok(EndpointId::from_bytes(key.as_slice().try_into()?)?))
            .transpose()
    }
}

#[cfg(test)]
#[path = "../tests/store_chat_shares.rs"]
mod tests;
