//! Shares of a chat's text that the user made, the servers that ask for them,
//! and the keys the user saved. A peer's queries take its key from the
//! connection, and no user.

use super::{Store, chats::SESSION_TITLE};
use crate::{
    account::user::UserKey,
    protocol::{ShareAsker, ShareCommitment, ShareNonce, ShareState},
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use iroh::EndpointId;
use sqlx::{PgConnection, Row};
use uuid::Uuid;

/// A share to save.
pub(crate) struct NewShare<'a> {
    pub(crate) id: Uuid,
    pub(crate) chat: Uuid,
    pub(crate) title: &'a str,
    /// The encoded `SharedCopy`.
    pub(crate) copy: &'a [u8],
    pub(crate) secret_hash: &'a [u8],
    pub(crate) state: ShareState,
    /// The saved person whose key alone may fetch it; without one it waits for
    /// an approval.
    pub(crate) person: Option<Uuid>,
    pub(crate) expires_at: DateTime<Utc>,
}

/// A share the user made, without its text.
pub(crate) struct ShareRow {
    pub(crate) id: Uuid,
    pub(crate) chat: Uuid,
    pub(crate) title: String,
    pub(crate) state: ShareState,
    pub(crate) copy_sent: bool,
    pub(crate) expires_at: DateTime<Utc>,
}

/// What `Store::cancel_chat_share` did.
pub(crate) enum CancelledShare {
    Cancelled,
    /// The other server has the copy already.
    Delivered,
    NotFound,
}

/// A server that waits for the user's approval.
pub(crate) struct RequestRow {
    pub(crate) id: Uuid,
    pub(crate) card: Uuid,
    pub(crate) share: Uuid,
    pub(crate) title: String,
    pub(crate) code: String,
    pub(crate) claimed_name: Option<String>,
    /// The name the user saved its key under.
    pub(crate) person: Option<String>,
}

/// A key the user saved.
pub(crate) struct PersonRow {
    pub(crate) id: Uuid,
    pub(crate) name: String,
}

/// The one request that a peer speaks for: its server, and what that server holds itself
/// to for one of its users.
#[derive(Clone)]
pub(crate) struct Requester {
    pub(crate) key: EndpointId,
    pub(crate) commitment: ShareCommitment,
}

/// What a peer asks with.
pub(crate) struct PeerAsk<'a> {
    pub(crate) secret_hash: &'a [u8],
    pub(crate) requester: &'a Requester,
    pub(crate) asker: &'a ShareAsker,
    pub(crate) claimed_name: Option<&'a str>,
    /// A fresh one, for a commitment that has none.
    pub(crate) nonce: ShareNonce,
    /// The most requests that one share may have.
    pub(crate) most_requests: i64,
    /// The most commitments that one key may ask for one share with.
    pub(crate) most_asks: i64,
}

/// What `Store::ask_for_share` found.
pub(crate) enum Asked {
    Found(AskedShare),
    /// The share has as many requests as it may. It holds who made it, the
    /// first time only, to be told.
    Full(Option<String>),
    Unavailable,
}

pub(crate) struct AskedShare {
    pub(crate) id: Uuid,
    /// The request, also after it starts over.
    pub(crate) card: Uuid,
    /// Who made it.
    pub(crate) user: String,
    pub(crate) expires_at: DateTime<Utc>,
    /// This server's nonce for the commitment.
    pub(crate) nonce: ShareNonce,
    /// Whether it ended a request that the user could see.
    pub(crate) replaced: bool,
}

/// What `Store::reveal_share_request` found.
pub(crate) struct Revealed {
    /// Whether the user has a new request to answer.
    pub(crate) asks: bool,
    /// Whether they had a notice of it before, with another code.
    pub(crate) told: bool,
}

/// What a share is to one peer, now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// The user has not answered.
    Waiting,
    Approved,
    Unavailable,
}

/// The shares that went with their user's access.
pub(crate) struct EndedShares {
    /// Those the user made.
    pub(crate) made: Vec<Uuid>,
    /// Those the user opened from someone's link.
    pub(crate) opened: Vec<Uuid>,
}

/// Drops the shares `user` made with their requests, the ones they opened and the people they
/// saved. A chat they added stays.
pub(super) async fn end_shares(tx: &mut PgConnection, user: &str) -> Result<EndedShares> {
    let made = sqlx::query_scalar("DELETE FROM chat_shares WHERE user_id = $1 RETURNING id")
        .bind(user)
        .fetch_all(&mut *tx)
        .await?;
    let opened = sqlx::query_scalar("DELETE FROM incoming_shares WHERE user_id = $1 RETURNING id")
        .bind(user)
        .fetch_all(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM share_people WHERE user_id = $1")
        .bind(user)
        .execute(tx)
        .await?;
    Ok(EndedShares { made, opened })
}

/// How a share that is not delivered ends: its text goes, and one that
/// expired already stays expired.
const CANCEL: &str = "copy = NULL, state = CASE WHEN expires_at <= now() AND state <> 'cancelled'
    THEN state ELSE 'cancelled' END";

/// The condition that leaves out what `shares`, a table, has of a member who was removed. Their
/// app can have been making or opening a share at that moment, which [`end_shares`] did not see.
pub(super) fn not_removed(shares: &str) -> String {
    format!(
        "NOT EXISTS (SELECT 1 FROM server_members m
             WHERE m.user_id = {shares}.user_id AND m.removed_at IS NOT NULL)"
    )
}

/// A state as the `state` column names it.
fn share_state(name: &str) -> ShareState {
    name.parse().unwrap_or(ShareState::Unknown)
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

    /// Saves a share of a chat the caller has checked is the user's; `false`
    /// when they have no such person. Removing the person at the same time
    /// waits for this, and then cancels the share.
    pub(crate) async fn create_chat_share(
        &self,
        user: &UserKey,
        share: NewShare<'_>,
    ) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        let bound_key: Option<Vec<u8>> = match share.person {
            Some(person) => {
                let key = sqlx::query_scalar(
                    "SELECT key FROM share_people WHERE id = $1 AND user_id = $2 FOR SHARE",
                )
                .bind(person)
                .bind(user.as_ref())
                .fetch_optional(&mut *tx)
                .await?;

                if key.is_none() {
                    return Ok(false);
                }

                key
            }
            None => None,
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
        .bind(<&str>::from(share.state))
        .bind(bound_key)
        .bind(share.expires_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// The shares the user made, newest first.
    pub(crate) async fn chat_shares(&self, user: &UserKey) -> Result<Vec<ShareRow>> {
        sqlx::query(
            "SELECT id, chat_id, title, copy_sent, expires_at,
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
                copy_sent: row.try_get("copy_sent")?,
                expires_at: row.try_get("expires_at")?,
            })
        })
        .collect()
    }

    /// Cancels the user's share `id`: its text and the requests waiting on it
    /// are dropped. An expired share stays expired.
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

        sqlx::query(&format!("UPDATE chat_shares SET {CANCEL} WHERE id = $1"))
            .bind(id)
            .execute(&mut *tx)
            .await?;
        drop_requests(&mut tx, &[id], None).await?;
        tx.commit().await?;
        Ok(CancelledShare::Cancelled)
    }

    /// The servers that wait for the user, by share.
    pub(crate) async fn share_requests(&self, user: &UserKey) -> Result<Vec<RequestRow>> {
        sqlx::query(
            "SELECT r.id, r.card, r.share_id, s.title, r.code, r.claimed_name, p.name AS person
             FROM chat_share_requests r
             JOIN chat_shares s ON s.id = r.share_id
             LEFT JOIN share_people p ON p.user_id = s.user_id AND p.key = r.requester_key
             WHERE s.user_id = $1 AND s.state = 'open' AND s.expires_at > now() AND NOT r.refused
                 AND r.code IS NOT NULL
             ORDER BY s.created_at, r.id",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|row| {
            Ok(RequestRow {
                id: row.try_get("id")?,
                card: row.try_get("card")?,
                share: row.try_get("share_id")?,
                title: row.try_get("title")?,
                code: row.try_get("code")?,
                claimed_name: row.try_get("claimed_name")?,
                person: row.try_get("person")?,
            })
        })
        .collect()
    }

    /// Binds the share that request `id` asks for to that request alone, drops
    /// the share's other requests, and saves the key under `save_as`. Returns the
    /// share, or `None` when the request no longer waits.
    pub(crate) async fn approve_share_request(
        &self,
        user: &UserKey,
        id: Uuid,
        save_as: Option<&str>,
    ) -> Result<Option<Uuid>> {
        let mut tx = self.pool.begin().await?;

        if !lock_requested_share(&mut tx, user, id).await? {
            return Ok(None);
        }

        let bound: Option<(Uuid, Vec<u8>)> = sqlx::query_as(
            "UPDATE chat_shares s SET state = 'bound', bound_key = r.requester_key,
                 bound_commitment = r.commitment
             FROM chat_share_requests r
             WHERE r.id = $1 AND NOT r.refused AND r.code IS NOT NULL AND s.id = r.share_id
                 AND s.state = 'open' AND s.expires_at > now()
             RETURNING s.id, s.bound_key",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((share, key)) = bound else {
            return Ok(None);
        };
        // Its nonce stays, so the code is the same when it dials again.
        drop_requests(&mut tx, &[share], Some(id)).await?;

        if let Some(name) = save_as {
            sqlx::query(
                "INSERT INTO share_people (id, user_id, key, name) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (user_id, key) DO UPDATE SET name = excluded.name",
            )
            .bind(Uuid::new_v4())
            .bind(user.as_ref())
            .bind(key)
            .bind(name)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(Some(share))
    }

    /// Refuses request `id` and leaves its share open to others. Returns
    /// the share, or `None` when the request no longer waits.
    pub(crate) async fn refuse_share_request(
        &self,
        user: &UserKey,
        id: Uuid,
    ) -> Result<Option<Uuid>> {
        let mut tx = self.pool.begin().await?;

        if !lock_requested_share(&mut tx, user, id).await? {
            return Ok(None);
        }

        let share = sqlx::query_scalar(
            "UPDATE chat_share_requests r SET refused = TRUE FROM chat_shares s
             WHERE r.id = $1 AND NOT r.refused AND r.code IS NOT NULL AND s.id = r.share_id
                 AND s.state = 'open' AND s.expires_at > now()
             RETURNING r.share_id",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(share)
    }

    /// The keys the user saved, by name.
    pub(crate) async fn share_people(&self, user: &UserKey) -> Result<Vec<PersonRow>> {
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id, name FROM share_people WHERE user_id = $1 ORDER BY name, id",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, name)| PersonRow { id, name })
            .collect())
    }

    /// Forgets saved person `id` and cancels the shares bound to their key that
    /// are not delivered. Returns those shares, or `None` for no such person.
    pub(crate) async fn remove_share_person(
        &self,
        user: &UserKey,
        id: Uuid,
    ) -> Result<Option<Vec<Uuid>>> {
        let mut tx = self.pool.begin().await?;
        let key: Option<Vec<u8>> = sqlx::query_scalar(
            "DELETE FROM share_people WHERE id = $1 AND user_id = $2 RETURNING key",
        )
        .bind(id)
        .bind(user.as_ref())
        .fetch_optional(&mut *tx)
        .await?;
        let Some(key) = key else {
            return Ok(None);
        };
        let cancelled: Vec<Uuid> = sqlx::query_scalar(&format!(
            "UPDATE chat_shares SET {CANCEL}
             WHERE user_id = $1 AND bound_key = $2 AND state = 'bound' RETURNING id"
        ))
        .bind(user.as_ref())
        .bind(key)
        .fetch_all(&mut *tx)
        .await?;
        drop_requests(&mut tx, &cancelled, None).await?;
        tx.commit().await?;
        Ok(Some(cancelled))
    }

    /// Finds the share a peer asks for, and saves its request with a nonce, which
    /// the peer gets after. The user does not see the request yet.
    pub(crate) async fn ask_for_share(&self, ask: PeerAsk<'_>) -> Result<Asked> {
        let mut tx = self.pool.begin().await?;
        let share = sqlx::query(&format!(
            "SELECT id, user_id, state = 'bound' AS bound, expires_at FROM chat_shares
             WHERE secret_hash = $1 AND state IN ('open', 'bound') AND copy IS NOT NULL
                 AND expires_at > now() AND (bound_key IS NULL OR bound_key = $2)
                 AND (bound_commitment IS NULL OR bound_commitment = $3) AND {}
             FOR UPDATE",
            not_removed("chat_shares")
        ))
        .bind(ask.secret_hash)
        .bind(&ask.requester.key.as_bytes()[..])
        .bind(&ask.requester.commitment.0[..])
        .fetch_optional(&mut *tx)
        .await?;
        let Some(share) = share else {
            return Ok(Asked::Unavailable);
        };
        let key = &ask.requester.key.as_bytes()[..];
        let commitment = &ask.requester.commitment.0[..];
        let asker = &ask.asker.0[..];
        let mut found = AskedShare {
            id: share.try_get("id")?,
            card: Uuid::new_v4(),
            user: share.try_get("user_id")?,
            expires_at: share.try_get("expires_at")?,
            nonce: ask.nonce,
            replaced: false,
        };
        // The commitment comes first: an account merge changes the asker of a request
        // that waits.
        let before = sqlx::query(
            "SELECT id, card, refused, commitment = $3 AS same, nonce, code IS NOT NULL AS shown
             FROM chat_share_requests
             WHERE share_id = $1 AND requester_key = $2 AND (commitment = $3 OR asker = $4)
             ORDER BY commitment = $3 DESC LIMIT 1",
        )
        .bind(found.id)
        .bind(key)
        .bind(commitment)
        .bind(asker)
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(before) = &before {
            if before.try_get("refused")? {
                return Ok(Asked::Unavailable);
            }

            found.card = before.try_get("card")?;

            if before.try_get("same")? {
                let nonce: Vec<u8> = before.try_get("nonce")?;
                found.nonce = ShareNonce(nonce.as_slice().try_into()?);
                return Ok(Asked::Found(found));
            }
        }

        let (requests, asks): (i64, i64) = sqlx::query_as(
            "SELECT count(*), coalesce(sum(asks) FILTER (WHERE requester_key = $2), 0)
             FROM chat_share_requests WHERE share_id = $1",
        )
        .bind(found.id)
        .bind(key)
        .fetch_one(&mut *tx)
        .await?;

        if asks >= ask.most_asks {
            return Ok(Asked::Unavailable);
        }

        if let Some(before) = before {
            // The code changes with it, so an answer to the old request finds nothing.
            sqlx::query(
                "UPDATE chat_share_requests
                 SET id = $2, claimed_name = $3, commitment = $4, nonce = $5, code = NULL,
                     asks = asks + 1
                 WHERE id = $1",
            )
            .bind(before.try_get::<Uuid, _>("id")?)
            .bind(Uuid::new_v4())
            .bind(ask.claimed_name)
            .bind(commitment)
            .bind(&found.nonce.0[..])
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            found.replaced = !share.try_get::<bool, _>("bound")? && before.try_get("shown")?;
            return Ok(Asked::Found(found));
        }

        if requests >= ask.most_requests {
            let user = sqlx::query_scalar(
                "UPDATE chat_shares SET crowded = TRUE WHERE id = $1 AND NOT crowded
                 RETURNING user_id",
            )
            .bind(found.id)
            .fetch_optional(&mut *tx)
            .await?;
            tx.commit().await?;
            return Ok(Asked::Full(user));
        }

        sqlx::query(
            "INSERT INTO chat_share_requests (id, share_id, requester_key, asker, card,
                 claimed_name, commitment, nonce)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(Uuid::new_v4())
        .bind(found.id)
        .bind(key)
        .bind(asker)
        .bind(found.card)
        .bind(ask.claimed_name)
        .bind(commitment)
        .bind(&found.nonce.0[..])
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Asked::Found(found))
    }

    /// Saves `code` for the request of `requester`, which showed the nonce it holds itself
    /// to after it got `nonce`. The user sees the request from here on, and a link for a
    /// saved person is for this request alone. `None` when the request is gone.
    pub(crate) async fn reveal_share_request(
        &self,
        share: Uuid,
        requester: &Requester,
        nonce: &ShareNonce,
        code: &str,
    ) -> Result<Option<Revealed>> {
        let mut tx = self.pool.begin().await?;
        let commitment = &requester.commitment.0[..];
        let bound: Option<bool> = sqlx::query_scalar(
            "SELECT state = 'bound' FROM chat_shares
             WHERE id = $1 AND state IN ('open', 'bound') AND expires_at > now()
                 AND (bound_commitment IS NULL OR bound_commitment = $2)
             FOR UPDATE",
        )
        .bind(share)
        .bind(commitment)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(bound) = bound else {
            return Ok(None);
        };

        // An older connection can have another nonce, and so another code.
        let revealed: Option<(Uuid, bool, bool)> = sqlx::query_as(
            "UPDATE chat_share_requests r SET code = $5, told = TRUE
             FROM (SELECT id, code, told FROM chat_share_requests
                   WHERE share_id = $1 AND requester_key = $2 AND commitment = $3 AND nonce = $4
                       AND NOT refused) was
             WHERE r.id = was.id
             RETURNING r.id, was.code IS NULL, was.told",
        )
        .bind(share)
        .bind(&requester.key.as_bytes()[..])
        .bind(commitment)
        .bind(&nonce.0[..])
        .bind(code)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((request, first, told)) = revealed else {
            return Ok(None);
        };

        if bound {
            sqlx::query("UPDATE chat_shares SET bound_commitment = $2 WHERE id = $1")
                .bind(share)
                .bind(commitment)
                .execute(&mut *tx)
                .await?;
            drop_requests(&mut tx, &[share], Some(request)).await?;
        }

        tx.commit().await?;
        Ok(Some(Revealed {
            asks: !bound && first,
            told,
        }))
    }

    /// What `share` is to `requester`, now.
    pub(crate) async fn share_standing(
        &self,
        share: Uuid,
        requester: &Requester,
    ) -> Result<Standing> {
        let approved: Option<bool> = sqlx::query_scalar(
            "SELECT s.state = 'bound' FROM chat_shares s
             WHERE s.id = $1 AND s.copy IS NOT NULL AND s.expires_at > now()
                 AND (s.state = 'bound' AND s.bound_key = $2 AND s.bound_commitment = $3
                     OR s.state = 'open' AND EXISTS (
                         SELECT 1 FROM chat_share_requests r
                         WHERE r.share_id = s.id AND r.requester_key = $2 AND r.commitment = $3
                             AND NOT r.refused))",
        )
        .bind(share)
        .bind(&requester.key.as_bytes()[..])
        .bind(&requester.commitment.0[..])
        .fetch_optional(&self.pool)
        .await?;
        Ok(match approved {
            Some(true) => Standing::Approved,
            Some(false) => Standing::Waiting,
            None => Standing::Unavailable,
        })
    }

    /// The encoded copy of `share`, only while it is bound to `requester`.
    pub(crate) async fn approved_copy(
        &self,
        share: Uuid,
        requester: &Requester,
    ) -> Result<Option<Vec<u8>>> {
        Ok(sqlx::query_scalar(
            "SELECT copy FROM chat_shares
             WHERE id = $1 AND state = 'bound' AND bound_key = $2 AND bound_commitment = $3
                 AND copy IS NOT NULL AND expires_at > now()",
        )
        .bind(share)
        .bind(&requester.key.as_bytes()[..])
        .bind(&requester.commitment.0[..])
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Records that the whole copy of `share` went out to `requester`.
    pub(crate) async fn note_copy_sent(&self, share: Uuid, requester: &Requester) -> Result<()> {
        sqlx::query(
            "UPDATE chat_shares SET copy_sent = TRUE
             WHERE id = $1 AND bound_key = $2 AND bound_commitment = $3",
        )
        .bind(share)
        .bind(&requester.key.as_bytes()[..])
        .bind(&requester.commitment.0[..])
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Records that `requester` has the copy of `share`, and drops it here. A share
    /// cancelled after the copy went out is delivered as well: the other server has it.
    pub(crate) async fn deliver_share(&self, share: Uuid, requester: &Requester) -> Result<()> {
        sqlx::query(
            "WITH delivered AS (
                 UPDATE chat_shares SET state = 'delivered', copy = NULL
                 WHERE id = $1 AND bound_key = $2 AND bound_commitment = $3 RETURNING id)
             DELETE FROM chat_share_requests WHERE share_id IN (SELECT id FROM delivered)",
        )
        .bind(share)
        .bind(&requester.key.as_bytes()[..])
        .bind(&requester.commitment.0[..])
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

/// Locks the user's share that request `id` asks for, so answers to its
/// requests run one after the other; `false` when there is none.
async fn lock_requested_share(tx: &mut PgConnection, user: &UserKey, id: Uuid) -> Result<bool> {
    let share: Option<Uuid> = sqlx::query_scalar(
        "SELECT s.id FROM chat_shares s JOIN chat_share_requests r ON r.share_id = s.id
         WHERE r.id = $1 AND s.user_id = $2 FOR UPDATE OF s",
    )
    .bind(id)
    .bind(user.as_ref())
    .fetch_optional(tx)
    .await?;
    Ok(share.is_some())
}

/// Drops the requests for `shares`, but `kept`.
async fn drop_requests(tx: &mut PgConnection, shares: &[Uuid], kept: Option<Uuid>) -> Result<()> {
    sqlx::query(
        "DELETE FROM chat_share_requests WHERE share_id = ANY($1) AND id IS DISTINCT FROM $2",
    )
    .bind(shares)
    .bind(kept)
    .execute(tx)
    .await?;
    Ok(())
}

#[cfg(test)]
#[path = "../tests/store_chat_shares.rs"]
mod tests;
