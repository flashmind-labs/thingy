//! Shares the user opened from someone's link, while another server is asked
//! for the copy.

use super::Store;
use crate::{account::user::UserKey, protocol::IncomingState};
use anyhow::Result;
use chrono::{DateTime, Utc};
use iroh::EndpointId;
use sqlx::{Row, postgres::PgRow};
use uuid::Uuid;

/// A link the user opens.
pub(crate) struct NewIncoming<'a> {
    pub(crate) sender: &'a EndpointId,
    /// The link's secret, sealed.
    pub(crate) secret: &'a [u8],
    pub(crate) secret_hash: &'a [u8],
    pub(crate) code: &'a str,
    pub(crate) expires_at: DateTime<Utc>,
}

/// A share the user opened.
pub(crate) struct IncomingRow {
    pub(crate) id: Uuid,
    pub(crate) code: String,
    pub(crate) state: IncomingState,
    /// The encoded `SharedCopy`, once it is here.
    pub(crate) copy: Option<Vec<u8>>,
    /// The name the user saved the sender's key under.
    pub(crate) from: Option<String>,
}

/// A share whose sender still has to be asked, or told.
pub(crate) struct PendingShare {
    pub(crate) sender: EndpointId,
    /// The link's secret, sealed.
    pub(crate) secret: Vec<u8>,
    pub(crate) secret_hash: Vec<u8>,
    /// Whether the copy is here, and only its receipt is due.
    pub(crate) stored: bool,
    pub(crate) expires_at: DateTime<Utc>,
}

/// The columns an `IncomingRow` reads.
const INCOMING: &str = "SELECT i.id, i.code, i.copy, p.name AS person,
         CASE WHEN i.state = 'waiting' AND i.expires_at <= now() THEN 'unavailable'
             ELSE i.state END AS state
     FROM incoming_shares i
     LEFT JOIN share_people p ON p.user_id = i.user_id AND p.key = i.sender_key";

fn incoming_row(row: &PgRow) -> Result<IncomingRow> {
    let state: &str = row.try_get("state")?;
    Ok(IncomingRow {
        id: row.try_get("id")?,
        code: row.try_get("code")?,
        state: state.parse().unwrap_or(IncomingState::Unknown),
        copy: row.try_get("copy")?,
        from: row.try_get("person")?,
    })
}

impl Store {
    /// Saves a link the user opened, or starts over one that ended with no
    /// copy. Returns whether it did either: a link that waits or has its copy
    /// stays as it is.
    pub(crate) async fn open_incoming_share(
        &self,
        user: &UserKey,
        share: NewIncoming<'_>,
    ) -> Result<bool> {
        let started = sqlx::query(
            "INSERT INTO incoming_shares AS i
                 (id, user_id, sender_key, secret, secret_hash, code, state, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, 'waiting', $7)
             ON CONFLICT (user_id, sender_key, secret_hash) DO UPDATE
             SET state = 'waiting', secret = excluded.secret, expires_at = excluded.expires_at
             WHERE i.state = 'unavailable' OR i.state = 'waiting' AND i.expires_at <= now()",
        )
        .bind(Uuid::new_v4())
        .bind(user.as_ref())
        .bind(&share.sender.as_bytes()[..])
        .bind(share.secret)
        .bind(share.secret_hash)
        .bind(share.code)
        .bind(share.expires_at)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(started > 0)
    }

    /// The shares the user opened and has not added to their chats, newest
    /// first.
    pub(crate) async fn incoming_shares(&self, user: &UserKey) -> Result<Vec<IncomingRow>> {
        sqlx::query(&format!(
            "{INCOMING} WHERE i.user_id = $1 AND i.chat_id IS NULL ORDER BY i.expires_at DESC, i.id"
        ))
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(incoming_row)
        .collect()
    }

    /// The share the user opened from `sender`'s link.
    pub(crate) async fn incoming_share(
        &self,
        user: &UserKey,
        sender: &EndpointId,
        secret_hash: &[u8],
    ) -> Result<Option<IncomingRow>> {
        sqlx::query(&format!(
            "{INCOMING} WHERE i.user_id = $1 AND i.sender_key = $2 AND i.secret_hash = $3"
        ))
        .bind(user.as_ref())
        .bind(&sender.as_bytes()[..])
        .bind(secret_hash)
        .fetch_optional(&self.pool)
        .await?
        .as_ref()
        .map(incoming_row)
        .transpose()
    }

    /// Every user's shares whose sender still has to be asked, or told.
    pub(crate) async fn pending_incoming_shares(&self) -> Result<Vec<Uuid>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM incoming_shares
             WHERE (state = 'waiting' OR receipt_due) AND expires_at > now()",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Share `id`, while its sender still has to be asked, or told.
    pub(crate) async fn pending_incoming_share(&self, id: Uuid) -> Result<Option<PendingShare>> {
        sqlx::query(
            "SELECT sender_key, secret, secret_hash, expires_at, state = 'ready' AS stored
             FROM incoming_shares
             WHERE id = $1 AND (state = 'waiting' OR receipt_due) AND expires_at > now()",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .map(|row| {
            let sender: Vec<u8> = row.try_get("sender_key")?;
            Ok(PendingShare {
                sender: EndpointId::from_bytes(sender.as_slice().try_into()?)?,
                secret: row.try_get("secret")?,
                secret_hash: row.try_get("secret_hash")?,
                stored: row.try_get("stored")?,
                expires_at: row.try_get("expires_at")?,
            })
        })
        .transpose()
    }

    /// Keeps the copy of share `id`, with its receipt due. Returns its user, or
    /// `None` when the share no longer waits.
    pub(crate) async fn keep_incoming_copy(&self, id: Uuid, copy: &[u8]) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "UPDATE incoming_shares SET state = 'ready', copy = $2, receipt_due = TRUE
             WHERE id = $1 AND state = 'waiting' RETURNING user_id",
        )
        .bind(id)
        .bind(copy)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Ends the wait of share `id`: the sender's server has nothing more to
    /// give. Returns its user when that leaves them without a copy.
    pub(crate) async fn end_incoming_share(&self, id: Uuid) -> Result<Option<String>> {
        let ended: Option<(String, bool)> = sqlx::query_as(
            "UPDATE incoming_shares SET receipt_due = FALSE,
                 state = CASE state WHEN 'waiting' THEN 'unavailable' ELSE state END
             WHERE id = $1 RETURNING user_id, state = 'unavailable'",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(ended.and_then(|(user, without)| without.then_some(user)))
    }
}
