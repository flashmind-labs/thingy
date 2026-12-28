//! Sharing a chat's text with another server: the frozen copy and its link.

use crate::{
    account::user::User,
    agent::steps,
    protocol::{
        ApiError, HistoryEntry, MadeShare, SecretText, ShareSecret, ShareState, ShareTicket,
        SharedCopy, SharedText, Speaker, http,
    },
    store::{CancelledShare, NewShare},
};
use chacha20poly1305::aead::Generate;
use chrono::{TimeDelta, Utc};
use iroh::EndpointId;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};
use uuid::Uuid;

/// The most bytes an encoded copy takes. Both servers check it, so it bounds
/// what a peer can send.
pub(crate) const MAX_COPY_BYTES: usize = 4 * 1024 * 1024;
/// How long a link works.
const SHARE_LIFE: TimeDelta = TimeDelta::days(7);
/// What stands in for an interactive block, which would act as whoever views it.
const CARD_NOTE: &str = "[Interactive card, not shared]";

/// Whether this server can share: a link names its iroh endpoint ID, which
/// must be the same after a restart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sharing {
    /// Links name this endpoint.
    On(EndpointId),
    /// The config has `iroh = false`.
    IrohOff,
    /// No `secret_key` is saved.
    #[default]
    NoSecretKey,
}

impl Sharing {
    pub fn new(iroh: bool, saved_key: bool, server: EndpointId) -> Self {
        match (iroh, saved_key) {
            (false, _) => Self::IrohOff,
            (true, false) => Self::NoSecretKey,
            (true, true) => Self::On(server),
        }
    }
}

/// What the server keeps of a link's secret, to know it again.
pub(crate) fn secret_hash(secret: &ShareSecret) -> [u8; 32] {
    blake3::hash(&secret.0).into()
}

/// Why a chat's text is not one that can be shared.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Unshareable {
    #[error("this chat has no text to share")]
    Empty,
    #[error("this chat is too long to share")]
    TooLarge,
    #[error("this chat could not be encoded")]
    Encode(#[from] rmp_serde::encode::Error),
}

impl From<Unshareable> for ApiError {
    fn from(error: Unshareable) -> Self {
        match error {
            Unshareable::Empty | Unshareable::TooLarge => Self::bad_request(error.to_string()),
            Unshareable::Encode(error) => anyhow::Error::from(error).into(),
        }
    }
}

/// `copy` as it may travel, with its encoded bytes: no interactive blocks, no
/// empty messages, some text and at most `MAX_COPY_BYTES`. The sender runs it
/// on what it shares; the recipient must run it on what it gets, as it does
/// not trust the sender.
pub(crate) fn sharable(mut copy: SharedCopy) -> Result<(SharedCopy, Vec<u8>), Unshareable> {
    for message in &mut copy.messages {
        message.text = without_cards(&message.text);
    }

    copy.messages
        .retain(|message| !message.text.trim().is_empty());

    if copy.messages.is_empty() {
        return Err(Unshareable::Empty);
    }

    let encoded = http::encode(&copy)?;

    if encoded.len() > MAX_COPY_BYTES {
        return Err(Unshareable::TooLarge);
    }

    Ok((copy, encoded))
}

/// `text` with each fenced `openui` block replaced by `CARD_NOTE`. It reads
/// Markdown as the desktop does (`apps/desktop/core/src/chat/markdown.rs`),
/// which decides what gets drawn.
fn without_cards(text: &str) -> String {
    // The desktop drops this character before it looks for fences.
    let text = text.replace('\u{E000}', "");
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH;
    let mut out = String::with_capacity(text.len());
    let mut kept = 0;

    for (event, range) in Parser::new_ext(&text, options).into_offset_iter() {
        let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) = event else {
            continue;
        };

        if !is_card(&info) {
            continue;
        }

        out.push_str(&text[kept..range.start]);
        out.push_str(CARD_NOTE);
        kept = range.end;

        // The text after the block stays on its own line.
        if text[range].ends_with('\n') {
            out.push('\n');
        }
    }

    out.push_str(&text[kept..]);
    out
}

/// Whether a fence's info string names a language the desktop draws as a card.
fn is_card(info: &str) -> bool {
    info.split_whitespace().next().is_some_and(|language| {
        ["openui", "openui-lang", "openui-streaming"]
            .iter()
            .any(|card| language.eq_ignore_ascii_case(card))
    })
}

/// The user's side of sharing. Every method takes the signed-in user, and a
/// chat or share of anyone else is not found.
#[derive(Debug, Default)]
pub struct Shares {
    sharing: Sharing,
}

impl Shares {
    pub(crate) fn new(sharing: Sharing) -> Self {
        Self { sharing }
    }

    /// The endpoint links name, or which setting keeps sharing off.
    pub(crate) fn server(&self) -> Result<EndpointId, ApiError> {
        match self.sharing {
            Sharing::On(server) => Ok(server),
            Sharing::IrohOff => Err(ApiError::bad_request(
                "sharing needs iroh: set iroh = true in the server's config",
            )),
            Sharing::NoSecretKey => Err(ApiError::bad_request(
                "sharing needs a saved key: set secret_key in the server's config",
            )),
        }
    }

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

        let secret = ShareSecret(<[u8; 32]>::generate());
        let id = Uuid::new_v4();
        let expires_at = Utc::now() + SHARE_LIFE;
        user.create_chat_share(NewShare {
            id,
            chat,
            title: &copy.title,
            copy: &encoded,
            secret_hash: &secret_hash(&secret),
            bound_key,
            expires_at,
        })
        .await?;

        let state = match bound_key {
            Some(_) => ShareState::Bound,
            None => ShareState::Open,
        };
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
