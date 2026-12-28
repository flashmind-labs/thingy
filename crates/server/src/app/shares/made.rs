//! The shares a user makes: the frozen copy and its link.

use super::{Shares, copy::sharable, secret_hash};
use crate::{
    account::user::User,
    agent::steps,
    protocol::{
        ApiError, HistoryEntry, MadeShare, SecretText, ShareSecret, ShareState, ShareTicket,
        SharedCopy, SharedText, Speaker,
    },
    store::{CancelledShare, NewShare},
};
use chacha20poly1305::aead::Generate;
use chrono::{TimeDelta, Utc};
use uuid::Uuid;

/// How long a link works.
pub(super) const SHARE_LIFE: TimeDelta = TimeDelta::days(7);

impl Shares {
    /// The text `make` would share of `chat`, as it is now.
    pub async fn preview(&self, user: &User, chat: Uuid) -> Result<SharedCopy, ApiError> {
        Ok(self.freeze(user, chat).await?.0)
    }

    /// Freezes the text of `chat` and makes a link to it, for anyone to ask
    /// for, or for `person` alone without an approval.
    pub async fn make(
        &self,
        user: &User,
        chat: Uuid,
        person: Option<Uuid>,
    ) -> Result<MadeShare, ApiError> {
        let server = self.server()?;
        let (copy, encoded) = self.freeze(user, chat).await?;
        let bound_key = match person {
            Some(person) => Some(
                user.share_person_key(person)
                    .await?
                    .ok_or(ApiError::NotFound {})?,
            ),
            None => None,
        };

        let state = match bound_key {
            Some(_) => ShareState::Bound,
            None => ShareState::Open,
        };
        let secret = ShareSecret(<[u8; 32]>::generate());
        let id = Uuid::new_v4();
        let expires_at = Utc::now() + SHARE_LIFE;
        user.create_chat_share(NewShare {
            id,
            chat,
            title: &copy.title,
            copy: &encoded,
            secret_hash: &secret_hash(&secret),
            state,
            bound_key,
            expires_at,
        })
        .await?;

        let ticket = ShareTicket { server, secret };
        Ok(MadeShare {
            id,
            session_id: chat,
            title: copy.title,
            url: Some(SecretText::new(ticket.web_url())),
            state,
            expires_at: expires_at.timestamp_millis(),
        })
    }

    /// The shares the user made, newest first, without their links.
    pub async fn list(&self, user: &User) -> Result<Vec<MadeShare>, ApiError> {
        let shares = user.chat_shares().await?;
        Ok(shares
            .into_iter()
            .map(|share| MadeShare {
                id: share.id,
                session_id: share.chat,
                title: share.title,
                url: None,
                state: share.state,
                expires_at: share.expires_at.timestamp_millis(),
            })
            .collect())
    }

    /// Stops share `id` from being fetched; refused once it was delivered.
    pub async fn cancel(&self, user: &User, id: Uuid) -> Result<(), ApiError> {
        match user.cancel_chat_share(id).await? {
            CancelledShare::Cancelled => Ok(()),
            CancelledShare::Delivered => Err(ApiError::Conflict {
                message: "the chat was delivered already".into(),
            }),
            CancelledShare::NotFound => Err(ApiError::NotFound {}),
        }
    }

    /// The text of the user's chat `chat` as a share holds it, and encoded.
    async fn freeze(&self, user: &User, chat: Uuid) -> Result<(SharedCopy, Vec<u8>), ApiError> {
        let title = user
            .session_title(chat)
            .await?
            .ok_or(ApiError::NotFound {})?;
        let messages = user
            .session_messages(chat)
            .await?
            .ok_or(ApiError::NotFound {})?;

        // What the user typed and the replies; no tools or approvals.
        let messages = steps::history(&messages)
            .into_iter()
            .filter_map(|entry| match entry {
                HistoryEntry::User {
                    content, timestamp, ..
                } => Some((Speaker::User, content, timestamp)),
                HistoryEntry::Assistant {
                    content, timestamp, ..
                } => Some((Speaker::Assistant, content, timestamp)),
                HistoryEntry::Scheduled { .. } | HistoryEntry::Approval { .. } => None,
            })
            .map(|(from, text, sent_at)| SharedText {
                from,
                text,
                sent_at,
            })
            .collect();

        Ok(sharable(SharedCopy { title, messages })?)
    }
}
