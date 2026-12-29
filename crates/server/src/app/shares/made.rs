//! The shares a user makes: the frozen copy and its link, who asks for it, and
//! the people the user saved.

use super::{Shares, copy::sharable, secret_hash};
use crate::{
    account::user::User,
    agent::steps::{self, Detail},
    app::App,
    protocol::{
        AddressProblem, ApiError, CopyDigest, HistoryEntry, MadeShare, NoShareAddress, SecretText,
        ShareAddress, SharePerson, SharePreview, ShareRequest, ShareSecret, ShareState,
        ShareTicket, SharedCopy, SharedText, Speaker,
    },
    store::{CancelledShare, NewShare},
};
use anyhow::Context;
use chacha20poly1305::aead::Generate;
use chrono::Utc;
use tokio::task::spawn_blocking;
use uuid::Uuid;

/// The digest of a frozen copy, by its encoded bytes: its title, texts and times.
fn digest(encoded: &[u8]) -> CopyDigest {
    CopyDigest(blake3::hash(encoded).to_hex().to_string())
}

/// `MakeShare`'s answer to `problem`. An app that read the preview knows it before.
fn no_address(problem: AddressProblem) -> ApiError {
    ApiError::bad_request(match problem {
        AddressProblem::Missing | AddressProblem::Unknown => {
            "sharing needs a public https address for this server: its admin sets it in \
             Settings > Webhooks"
        }
        AddressProblem::NotHttps => {
            "sharing needs a public address that starts with https:// and has no user name in it: \
             the server's admin changes it in Settings > Webhooks"
        }
        AddressProblem::PublishAgain => {
            "the address on Cloudflare lets only webhooks through: to share chats, the server's admin \
             stops publishing, then publishes again"
        }
    })
}

impl App {
    /// The address that links to this server's shares start with now. A link holds all
    /// that a server needs to ask, so one made before a change still works in the app.
    pub async fn share_address(&self) -> Result<Result<ShareAddress, AddressProblem>, ApiError> {
        let Some(address) = self.public_url() else {
            return Ok(Err(AddressProblem::Missing));
        };

        if self.tunnel_hides_share_page().await? {
            return Ok(Err(AddressProblem::PublishAgain));
        }

        Ok(address.parse().map_err(|_| AddressProblem::NotHttps))
    }

    /// What `user` is told before they read a preview, when no link can be made.
    pub async fn no_share_address(&self, user: &User) -> Result<Option<NoShareAddress>, ApiError> {
        Ok(match self.share_address().await? {
            Ok(_) => None,
            Err(problem) => Some(NoShareAddress {
                problem,
                can_set: self.is_owner(user).await?,
            }),
        })
    }
}

impl Shares {
    /// The text `make` would share of `chat`, as it is now, with what keeps this server
    /// from making a link.
    pub async fn preview(
        &self,
        user: &User,
        chat: Uuid,
        no_address: Option<NoShareAddress>,
    ) -> Result<SharePreview, ApiError> {
        let (copy, encoded) = self.freeze(user, chat).await?;
        Ok(SharePreview {
            copy,
            digest: digest(&encoded),
            no_address,
        })
    }

    /// Freezes the text of `chat` and makes a link to it, for anyone to ask
    /// for, or for `person` alone without an approval. Refused when the text is no
    /// longer the one `seen` names, and without an `address` for the link.
    pub async fn make(
        &self,
        user: &User,
        chat: Uuid,
        person: Option<Uuid>,
        seen: &CopyDigest,
        address: Result<ShareAddress, AddressProblem>,
    ) -> Result<MadeShare, ApiError> {
        let server = self.exchange()?.endpoint.id();
        let address = address.map_err(no_address)?;
        let (copy, encoded) = self.freeze(user, chat).await?;

        if digest(&encoded) != *seen {
            return Err(ApiError::Conflict {
                message: "this chat changed since you looked at it".into(),
            });
        }

        let state = match person {
            Some(_) => ShareState::Bound,
            None => ShareState::Open,
        };
        let secret = ShareSecret(<[u8; 32]>::generate());
        let id = Uuid::new_v4();
        let expires_at = Utc::now() + self.times.life;
        let made = user
            .create_chat_share(NewShare {
                id,
                chat,
                title: &copy.title,
                copy: &encoded,
                secret_hash: &secret_hash(&secret),
                state,
                person,
                expires_at,
            })
            .await?;

        if !made {
            return Err(ApiError::NotFound {});
        }

        self.changed(user.id());

        let ticket = ShareTicket { server, secret };
        Ok(MadeShare {
            id,
            session_id: chat,
            title: copy.title,
            url: Some(SecretText::new(ticket.web_url(&address))),
            state,
            copy_sent: false,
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
                copy_sent: share.copy_sent,
                expires_at: share.expires_at.timestamp_millis(),
            })
            .collect())
    }

    /// Stops share `id` from being fetched; refused once it was delivered.
    pub async fn cancel(&self, user: &User, id: Uuid) -> Result<(), ApiError> {
        match user.cancel_chat_share(id).await? {
            CancelledShare::Cancelled => {
                self.wake(id);
                self.changed(user.id());
                Ok(())
            }
            CancelledShare::Delivered => Err(ApiError::Conflict {
                message: "the chat was delivered already".into(),
            }),
            CancelledShare::NotFound => Err(ApiError::NotFound {}),
        }
    }

    /// The servers that wait for the user's approval.
    pub async fn requests(&self, user: &User) -> Result<Vec<ShareRequest>, ApiError> {
        let requests = user.share_requests().await?;
        Ok(requests
            .into_iter()
            .map(|request| ShareRequest {
                id: request.id,
                card: request.card,
                share_id: request.share,
                title: request.title,
                code: request.code,
                claimed_name: request.claimed_name,
                person: request.person,
            })
            .collect())
    }

    /// Approves request `id`, which binds its share to that request and
    /// saves the requester's key under `save_as`; or refuses it, which leaves the share
    /// open to others.
    pub async fn answer_request(
        &self,
        user: &User,
        id: Uuid,
        approve: bool,
        save_as: Option<String>,
    ) -> Result<(), ApiError> {
        let name = save_as.as_deref().map(str::trim);

        if name == Some("") {
            return Err(ApiError::bad_request("a saved person needs a name"));
        }

        let share = match approve {
            true => user.approve_share_request(id, name).await?,
            false => user.refuse_share_request(id).await?,
        };
        self.wake(share.ok_or(ApiError::NotFound {})?);
        self.changed(user.id());
        Ok(())
    }

    /// The keys the user saved, by name.
    pub async fn people(&self, user: &User) -> Result<Vec<SharePerson>, ApiError> {
        let people = user.share_people().await?;
        Ok(people
            .into_iter()
            .map(|person| SharePerson {
                id: person.id,
                name: person.name,
            })
            .collect())
    }

    /// Forgets saved person `id` and cancels what they have not fetched.
    pub async fn remove_person(&self, user: &User, id: Uuid) -> Result<(), ApiError> {
        let cancelled = user.remove_share_person(id).await?;

        for share in cancelled.ok_or(ApiError::NotFound {})? {
            self.wake(share);
        }

        self.changed(user.id());
        Ok(())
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
        let messages = steps::history(&messages, Detail::Slim)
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

        // A long chat takes a while to check.
        let checked = spawn_blocking(move || sharable(SharedCopy { title, messages })).await;
        Ok(checked.context("checking a chat to share failed")??)
    }
}
