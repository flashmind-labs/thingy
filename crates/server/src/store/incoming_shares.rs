//! Shares the user opened from someone's link, while another server is asked
//! for the copy.

use super::{
    Store,
    chat_shares::not_removed,
    copied_chats::{copied, insert_copied},
};
use crate::{
    account::user::UserKey,
    agent::shared_chat::is_too_long_to_quote,
    protocol::{IncomingRefusal, IncomingState, Session, ShareNonce, SharedCopy, http},
};
use anyhow::{Context, Result};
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
    /// This server's nonce, sealed.
    pub(crate) nonce: &'a [u8],
    pub(crate) expires_at: DateTime<Utc>,
}

/// A share the user opened.
pub(crate) struct IncomingRow {
    pub(crate) id: Uuid,
    pub(crate) code: Option<String>,
    pub(crate) state: IncomingState,
    /// The title of the copy, once it is here.
    pub(crate) title: Option<String>,
    /// The encoded `SharedCopy`, once it is here and when it was asked for.
    pub(crate) copy: Option<Vec<u8>>,
    pub(crate) newest_only: bool,
    pub(crate) refusal: Option<IncomingRefusal>,
    /// The name the user saved the sender's key under.
    pub(crate) from: Option<String>,
}

/// A share whose sender still has to be asked, or told.
pub(crate) struct PendingShare {
    /// Who opened it.
    pub(crate) user: String,
    pub(crate) sender: EndpointId,
    /// The link's secret, sealed.
    pub(crate) secret: Vec<u8>,
    pub(crate) secret_hash: Vec<u8>,
    /// This server's nonce, sealed. Each seal differs, so it names the nonce too.
    pub(crate) nonce: Vec<u8>,
    /// Whether the copy is here, and only its receipt is due.
    pub(crate) stored: bool,
    pub(crate) expires_at: DateTime<Utc>,
}

/// What `Store::keep_sender_nonce` did.
pub(crate) enum KeptNonce {
    /// It is the first for this server's nonce. It holds the share's user.
    First(String),
    /// It is the one that was kept before.
    Same,
    /// Another one was kept before.
    Other,
    /// The share is gone, or has another nonce of this server's now.
    Gone,
}

/// Why the user cannot add or discard a share they opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum NotAnswered {
    /// They have no such share, or discarded it.
    #[error("not found")]
    NotFound,
    #[error("this chat has not arrived yet")]
    NotReady,
    #[error("there is no copy of this chat to add")]
    Unavailable,
    #[error("this chat was added to your chats already")]
    Added,
}

/// What an `IncomingRow` reads, with its copy when `with_copy`, a condition, holds.
fn incoming(with_copy: &str) -> String {
    format!(
        "SELECT i.id, i.code, i.title, i.newest_only, i.refusal, CASE WHEN {with_copy} THEN i.copy END AS copy,
             p.name AS person,
             CASE WHEN i.state = 'waiting' AND i.expires_at <= now() THEN 'unavailable'
                 ELSE i.state END AS state
         FROM incoming_shares i
         LEFT JOIN share_people p ON p.user_id = i.user_id AND p.key = i.sender_key"
    )
}

fn incoming_row(row: &PgRow) -> Result<IncomingRow> {
    let state: &str = row.try_get("state")?;
    let state = state.parse().unwrap_or(IncomingState::Unknown);
    let refusal: Option<&str> = row.try_get("refusal")?;
    let refusal = refusal.map_or(IncomingRefusal::Unavailable, |refusal| {
        refusal.parse().unwrap_or(IncomingRefusal::Unknown)
    });
    Ok(IncomingRow {
        id: row.try_get("id")?,
        code: row.try_get("code")?,
        state,
        newest_only: row.try_get("newest_only")?,
        refusal: (state == IncomingState::Unavailable).then_some(refusal),
        title: row.try_get("title")?,
        copy: row.try_get("copy")?,
        from: row.try_get("person")?,
    })
}

impl Store {
    /// Saves a link the user opened, or starts over one that ended with no
    /// copy. Returns whether it did either: a link that waits, has its copy or
    /// was added stays as it is.
    pub(crate) async fn open_incoming_share(
        &self,
        user: &UserKey,
        share: NewIncoming<'_>,
    ) -> Result<bool> {
        let started = sqlx::query(
            "INSERT INTO incoming_shares AS i
                 (id, user_id, sender_key, secret, secret_hash, nonce, state, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, 'waiting', $7)
             ON CONFLICT (user_id, sender_key, secret_hash) DO UPDATE
             SET state = 'waiting', refusal = NULL, secret = excluded.secret,
                 nonce = excluded.nonce, sender_nonce = NULL, code = NULL,
                 expires_at = excluded.expires_at
             WHERE i.state = 'unavailable' OR i.state = 'waiting' AND i.expires_at <= now()",
        )
        .bind(Uuid::new_v4())
        .bind(user.as_ref())
        .bind(&share.sender.as_bytes()[..])
        .bind(share.secret)
        .bind(share.secret_hash)
        .bind(share.nonce)
        .bind(share.expires_at)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(started > 0)
    }

    /// The shares the user opened and has not added to their chats, newest
    /// first. Only `copy_of` comes with its copy.
    pub(crate) async fn incoming_shares(
        &self,
        user: &UserKey,
        copy_of: Option<Uuid>,
    ) -> Result<Vec<IncomingRow>> {
        sqlx::query(&format!(
            "{} WHERE i.user_id = $1 AND i.state <> 'added' ORDER BY i.expires_at DESC, i.id",
            incoming("i.id = $2")
        ))
        .bind(user.as_ref())
        .bind(copy_of)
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
            "{} WHERE i.user_id = $1 AND i.sender_key = $2 AND i.secret_hash = $3",
            incoming("TRUE")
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
        sqlx::query(&format!(
            "SELECT user_id, sender_key, secret, secret_hash, nonce, expires_at,
                 state <> 'waiting' AS stored
             FROM incoming_shares
             WHERE id = $1 AND (state = 'waiting' OR receipt_due) AND expires_at > now()
                 AND {}",
            not_removed("incoming_shares")
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .map(|row| {
            let sender: Vec<u8> = row.try_get("sender_key")?;
            Ok(PendingShare {
                user: row.try_get("user_id")?,
                sender: EndpointId::from_bytes(sender.as_slice().try_into()?)?,
                secret: row.try_get("secret")?,
                secret_hash: row.try_get("secret_hash")?,
                nonce: row.try_get("nonce")?,
                stored: row.try_get("stored")?,
                expires_at: row.try_get("expires_at")?,
            })
        })
        .transpose()
    }

    /// Keeps `sender_nonce`, and the `code` it makes, when it is the first that the
    /// sender's server answers `nonce` with, a sealed nonce of share `id`. Only then,
    /// or when it is the same again, may that server see the nonce.
    pub(crate) async fn keep_sender_nonce(
        &self,
        id: Uuid,
        nonce: &[u8],
        sender_nonce: &ShareNonce,
        code: &str,
    ) -> Result<KeptNonce> {
        let first: Option<String> = sqlx::query_scalar(
            "UPDATE incoming_shares SET sender_nonce = $3, code = $4
             WHERE id = $1 AND nonce = $2 AND sender_nonce IS NULL RETURNING user_id",
        )
        .bind(id)
        .bind(nonce)
        .bind(&sender_nonce.0[..])
        .bind(code)
        .fetch_optional(&self.pool)
        .await?;

        if let Some(user) = first {
            return Ok(KeptNonce::First(user));
        }

        // The first one stays for as long as `nonce` does.
        let same: Option<bool> = sqlx::query_scalar(
            "SELECT sender_nonce = $3 FROM incoming_shares WHERE id = $1 AND nonce = $2",
        )
        .bind(id)
        .bind(nonce)
        .bind(&sender_nonce.0[..])
        .fetch_optional(&self.pool)
        .await?;
        Ok(match same {
            Some(true) => KeptNonce::Same,
            Some(false) => KeptNonce::Other,
            None => KeptNonce::Gone,
        })
    }

    /// Starts share `id` over with `fresh` in place of `nonce`, both sealed, and no
    /// code. Returns its user, or `None` when it no longer waits with that nonce.
    pub(crate) async fn renew_nonce(
        &self,
        id: Uuid,
        nonce: &[u8],
        fresh: &[u8],
    ) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "UPDATE incoming_shares SET nonce = $3, sender_nonce = NULL, code = NULL
             WHERE id = $1 AND nonce = $2 AND state = 'waiting' RETURNING user_id",
        )
        .bind(id)
        .bind(nonce)
        .bind(fresh)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Keeps the copy of share `id`, with its receipt due. Returns its user, or
    /// `None` when the share no longer waits.
    pub(crate) async fn keep_incoming_copy(
        &self,
        id: Uuid,
        copy: &SharedCopy,
        encoded: &[u8],
    ) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "UPDATE incoming_shares SET state = 'ready', title = $2, copy = $3, newest_only = $4,
                 receipt_due = TRUE
             WHERE id = $1 AND state = 'waiting' RETURNING user_id",
        )
        .bind(id)
        .bind(&copy.title)
        .bind(encoded)
        .bind(is_too_long_to_quote(&copied(copy)?))
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Settles share `id`: the sender's server is not asked again, so the secret
    /// and the nonce go. One without a copy ends because of `why`, and its user is returned.
    pub(crate) async fn end_incoming_share(
        &self,
        id: Uuid,
        why: IncomingRefusal,
    ) -> Result<Option<String>> {
        let ended: Option<(String, bool)> = sqlx::query_as(
            "UPDATE incoming_shares SET receipt_due = FALSE, secret = NULL, nonce = NULL,
                 refusal = CASE state WHEN 'waiting' THEN $2 ELSE refusal END,
                 state = CASE state WHEN 'waiting' THEN 'unavailable' ELSE state END
             WHERE id = $1 RETURNING user_id, state = 'unavailable'",
        )
        .bind(id)
        .bind(<&str>::from(why))
        .fetch_optional(&self.pool)
        .await?;
        Ok(ended.and_then(|(user, without)| without.then_some(user)))
    }

    /// Drops the secrets and nonces of the links whose time is over: no server is asked or
    /// told about them any more.
    pub(crate) async fn drop_expired_secrets(&self) -> Result<()> {
        sqlx::query(
            "UPDATE incoming_shares SET receipt_due = FALSE, secret = NULL, nonce = NULL
             WHERE expires_at <= now() AND secret IS NOT NULL",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Makes a chat of the copy of the user's share `id`. The share keeps no text,
    /// only what its receipt needs.
    pub(crate) async fn add_incoming_share(
        &self,
        user: &UserKey,
        id: Uuid,
    ) -> Result<Result<Session, NotAnswered>> {
        let mut tx = self.pool.begin().await?;
        // First, as a merge of two accounts does it, which moves the share later.
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR KEY SHARE")
            .bind(user.as_ref())
            .execute(&mut *tx)
            .await?;
        let row = sqlx::query(&format!(
            "{} WHERE i.user_id = $1 AND i.id = $2 FOR UPDATE OF i",
            incoming("TRUE")
        ))
        .bind(user.as_ref())
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(share) = row.as_ref().map(incoming_row).transpose()? else {
            return Ok(Err(NotAnswered::NotFound));
        };
        let copy: SharedCopy = match (share.state, share.copy) {
            (IncomingState::Ready, Some(copy)) => http::decode(&copy)?,
            (IncomingState::Waiting, _) => return Ok(Err(NotAnswered::NotReady)),
            (IncomingState::Added, _) => return Ok(Err(NotAnswered::Added)),
            _ => return Ok(Err(NotAnswered::Unavailable)),
        };

        let from = share.from.or(share.code).context("a copy with no code")?;
        let (chat, bumped) = insert_copied(&mut tx, user, &from, &copy).await?;
        sqlx::query(
            "UPDATE incoming_shares SET state = 'added', title = NULL, copy = NULL WHERE id = $1",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.announce(&bumped);
        let session = self.session_of(user, chat).await?;
        Ok(session.ok_or(NotAnswered::NotFound))
    }

    /// Forgets the user's share `id` with its copy, unless it was added.
    pub(crate) async fn discard_incoming_share(
        &self,
        user: &UserKey,
        id: Uuid,
    ) -> Result<Result<(), NotAnswered>> {
        let mut tx = self.pool.begin().await?;
        let added: Option<bool> = sqlx::query_scalar(
            "SELECT state = 'added' FROM incoming_shares WHERE user_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(user.as_ref())
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;

        match added {
            None => return Ok(Err(NotAnswered::NotFound)),
            Some(true) => return Ok(Err(NotAnswered::Added)),
            Some(false) => {}
        }

        sqlx::query("DELETE FROM incoming_shares WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Ok(()))
    }
}
