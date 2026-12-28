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
/// The most passes that clean a message; known texts settle in three.
const CLEANING_PASSES: usize = 6;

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
    #[error("this chat has a message that cannot be made safe to share")]
    Unsettled,
    #[error("this chat could not be encoded")]
    Encode(#[from] rmp_serde::encode::Error),
}

impl From<Unshareable> for ApiError {
    fn from(error: Unshareable) -> Self {
        match error {
            Unshareable::Empty | Unshareable::TooLarge | Unshareable::Unsettled => {
                Self::bad_request(error.to_string())
            }
            Unshareable::Encode(error) => anyhow::Error::from(error).into(),
        }
    }
}

/// `copy` as it may travel, with its encoded bytes: nothing in it draws a
/// card, no empty messages, some text and at most `MAX_COPY_BYTES`. The sender
/// runs it on what it shares; the recipient must run it on what it gets, as it
/// does not trust the sender.
pub(crate) fn sharable(mut copy: SharedCopy) -> Result<(SharedCopy, Vec<u8>), Unshareable> {
    for message in &mut copy.messages {
        message.text = without_cards(&message.text)?;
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

/// `text` cleaned until another pass changes nothing: a replaced block can
/// change how the text after it reads. A few passes settle it, and the cap
/// keeps a hostile text from costing more than that.
fn without_cards(text: &str) -> Result<String, Unshareable> {
    // The desktop drops this character before it reads the Markdown.
    let mut text = text.replace('\u{E000}', "");

    for _ in 0..CLEANING_PASSES {
        let cleaned = cleaning_pass(&text);

        if cleaned == text {
            return Ok(cleaned);
        }

        text = cleaned;
    }

    Err(Unshareable::Unsettled)
}

/// `text` with each fenced `openui` block replaced by `CARD_NOTE`, and every
/// HTML tag outside code made text. It reads Markdown as the desktop does
/// (`apps/desktop/core/src/chat/markdown.rs`), which decides what gets drawn.
fn cleaning_pass(text: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH;
    let mut out = String::with_capacity(text.len());
    let mut kept = 0;
    let mut spans = CodeSpans::default();

    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        let card = match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => is_card(&info),
            Event::Start(Tag::CodeBlock(CodeBlockKind::Indented)) => false,
            Event::Code(_) if spans.is_certain(text, range.start) => false,
            _ => continue,
        };
        push_without_tags(&mut out, &text[kept..range.start]);
        kept = range.end;

        if !card {
            out.push_str(&text[range]);
            continue;
        }

        out.push_str(CARD_NOTE);

        // The text after the block stays on its own line.
        if text[range].ends_with('\n') {
            out.push('\n');
        }
    }

    push_without_tags(&mut out, &text[kept..]);
    out
}

/// Appends `text` with no HTML tag left in it: a word joiner, which does not
/// show, follows each `<` that could start one. Escaping only what parses as
/// HTML is not enough, since the desktop copies some LaTeX into the page as is.
fn push_without_tags(out: &mut String, text: &str) {
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        out.push(c);

        let opens_tag = c == '<'
            && chars
                .peek()
                .is_some_and(|&next| next.is_ascii_alphabetic() || "/!?".contains(next));

        if opens_tag {
            out.push('\u{2060}');
        }
    }
}

/// Tells which code spans the desktop surely reads as code. It rewrites math
/// delimiters before it parses, so after one of them in the same paragraph,
/// what reads here as code may be math there.
#[derive(Default)]
struct CodeSpans {
    /// How far the text was looked at.
    seen: usize,
    /// The paragraph at `seen` holds a math delimiter before it.
    after_math: bool,
}

impl CodeSpans {
    /// Whether the span at `start` is code. Spans are asked about in order.
    fn is_certain(&mut self, text: &str, start: usize) -> bool {
        let mut unseen = &text[self.seen..start];

        if let Some(blank) = unseen.rfind("\n\n") {
            unseen = &unseen[blank..];
            self.after_math = false;
        }

        self.after_math |= ["$", "\\(", "\\)", "\\[", "\\]"]
            .iter()
            .any(|delimiter| unseen.contains(delimiter));
        self.seen = start;
        !self.after_math
    }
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
