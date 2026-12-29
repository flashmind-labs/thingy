//! Sending a text copy of a chat from one server straight to another.
//!
//! The sender makes a link that holds a `ShareTicket`. The recipient's server
//! dials the sender's server on `SHARE_ALPN`, and they say in turn:
//!
//! 1. Recipient: a `PeerRequest`, with a commitment to a random nonce.
//! 2. Sender: `PeerReply::Nonce`, a random nonce of its own.
//! 3. Recipient: a `PeerReveal`, the nonce it committed to.
//! 4. Sender: `PeerReply::Waiting`. Its user approves the recipient's key, after
//!    both users compare the code of `ShareHandshake`. Then `PeerReply::Copy`.
//! 5. Recipient: a `PeerReceipt`, once the copy is stored.
//! 6. Sender: `PeerReply::Unavailable`, as the share is used.
//!
//! The code holds both nonces, and each server fixes its own before it sees the
//! other. So nobody between the two can look for a value that makes the codes on
//! both screens the same.

use crate::{SecretText, link::CODE_ALPHABET, report::base32};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};
use url::Url;
use uuid::Uuid;

/// The protocol one server speaks to another to fetch a shared chat.
pub const SHARE_ALPN: &[u8] = b"thingy-share/1";

/// The page of a server that hands a share link to the app. It is under the
/// server's public address, whatever path that has.
pub const SHARE_PATH: &str = "/s";
const APP_PREFIX: &str = "thingy://share#";
const TICKET_VERSION: u8 = 1;
/// The version, the server's ID and the secret.
const TICKET_BYTES: usize = 1 + 32 + 32;
/// The shortest text read as a ticket: the version and the server's ID.
const MIN_TICKET_BYTES: usize = 1 + 32;
const CODE_CONTEXT: &str = "thingy-share-code/1";
const COMMITMENT_CONTEXT: &str = "thingy-share-commitment/1";

/// The random part of a share link. Whoever holds it may ask for the chat.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ShareSecret(#[serde(with = "serde_bytes")] pub [u8; 32]);

impl fmt::Debug for ShareSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ShareSecret(hidden)")
    }
}

/// The public https address of a server, which its share links start with. It can
/// have a port, and a path that a proxy puts before the server's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareAddress(Url);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("not an https address that share links can start with")]
pub struct NotShareAddress;

/// Whether `url` can be the address of a share link. A name or a password in it
/// would go out with each link, or make it look like one of another host.
fn is_web(url: &Url) -> bool {
    url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
}

impl FromStr for ShareAddress {
    type Err = NotShareAddress;

    fn from_str(address: &str) -> Result<Self, NotShareAddress> {
        Url::parse(address)
            .ok()
            .filter(|url| is_web(url) && url.query().is_none() && url.fragment().is_none())
            .map(Self)
            .ok_or(NotShareAddress)
    }
}

/// What a share link holds: the sender's server and the share's secret. It
/// never holds an IP address or a relay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareTicket {
    pub server: EndpointId,
    pub secret: ShareSecret,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TicketError {
    #[error("not a share link")]
    Malformed,
    #[error("the share link needs a newer version of Thingy")]
    Version,
}

impl ShareTicket {
    /// The link to send to a person, on the sender's own server. The ticket is in
    /// the fragment, so a browser does not send it to that server or a proxy.
    pub fn web_url(&self, ShareAddress(address): &ShareAddress) -> String {
        let mut url = address.clone();
        url.set_path(&format!(
            "{}{SHARE_PATH}",
            address.path().trim_end_matches('/')
        ));
        url.set_fragment(Some(&self.encode()));
        url.into()
    }

    /// The link that opens the app.
    pub fn app_url(&self) -> String {
        format!("{APP_PREFIX}{}", self.encode())
    }

    fn encode(&self) -> String {
        let mut bytes = Vec::with_capacity(TICKET_BYTES);
        bytes.push(TICKET_VERSION);
        bytes.extend_from_slice(self.server.as_bytes());
        bytes.extend_from_slice(&self.secret.0);
        URL_SAFE_NO_PAD.encode(bytes)
    }
}

/// The ticket in web link `link`, on any https host. Whoever sent the link chose
/// the host, so it says nothing of them, and nothing here opens it.
fn web_ticket(link: &str) -> Option<String> {
    let url = Url::parse(link).ok().filter(is_web)?;
    let path = url.path();
    path.strip_suffix('/')
        .unwrap_or(path)
        .ends_with(SHARE_PATH)
        .then(|| url.fragment().map(str::to_owned))?
}

/// Reads a web link, an app link or the bare ticket.
impl FromStr for ShareTicket {
    type Err = TicketError;

    fn from_str(link: &str) -> Result<Self, TicketError> {
        let link = link.trim();
        let ticket = match link.strip_prefix(APP_PREFIX) {
            Some(ticket) => ticket.to_owned(),
            None => web_ticket(link).unwrap_or_else(|| link.to_owned()),
        };
        let bytes = URL_SAFE_NO_PAD
            .decode(ticket)
            .map_err(|_| TicketError::Malformed)?;

        // The version comes before the length: a newer ticket may be longer.
        // Shorter text than a version and an ID is not a ticket at all.
        let (&version, rest) = bytes.split_first().ok_or(TicketError::Malformed)?;
        if version != TICKET_VERSION {
            return Err(match bytes.len() {
                ..MIN_TICKET_BYTES => TicketError::Malformed,
                _ => TicketError::Version,
            });
        }

        let (server, secret) = rest
            .split_first_chunk::<32>()
            .ok_or(TicketError::Malformed)?;
        Ok(Self {
            server: EndpointId::from_bytes(server).map_err(|_| TicketError::Malformed)?,
            secret: ShareSecret(secret.try_into().map_err(|_| TicketError::Malformed)?),
        })
    }
}

/// A random value that one server chose for one request.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ShareNonce(#[serde(with = "serde_bytes")] pub [u8; 32]);

impl fmt::Debug for ShareNonce {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ShareNonce(hidden)")
    }
}

impl ShareNonce {
    /// What `requester` tells `sender` of its nonce before it has the other one:
    /// nothing of the nonce, but no other nonce fits it.
    pub fn commitment(&self, requester: &EndpointId, sender: &EndpointId) -> ShareCommitment {
        let mut hasher = blake3::Hasher::new_derive_key(COMMITMENT_CONTEXT);
        hasher.update(&self.0);
        hasher.update(requester.as_bytes());
        hasher.update(sender.as_bytes());
        ShareCommitment(hasher.finalize().into())
    }
}

/// A hash that holds a server to a `ShareNonce` it has not shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ShareCommitment(#[serde(with = "serde_bytes")] pub [u8; 32]);

/// Names who on the requester's server asks, for one link only. The sender cannot tell
/// who it is, and it proves nothing: it only keeps two users of one server apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ShareAsker(#[serde(with = "serde_bytes")] pub [u8; 32]);

/// What two servers have in common once each has the nonce of the other. The IDs
/// are those that the connection proves.
#[derive(Debug, Clone, Copy)]
pub struct ShareHandshake<'a> {
    pub sender: &'a EndpointId,
    pub requester: &'a EndpointId,
    pub secret: &'a ShareSecret,
    pub requester_nonce: &'a ShareNonce,
    pub sender_nonce: &'a ShareNonce,
}

impl ShareHandshake<'_> {
    /// The code both users compare before the sender approves, such as
    /// `K7QF-9M2T-XR4D`: the first 60 bits of a hash of all of it.
    pub fn code(&self) -> String {
        let mut hasher = blake3::Hasher::new_derive_key(CODE_CONTEXT);
        hasher.update(self.sender.as_bytes());
        hasher.update(self.requester.as_bytes());
        hasher.update(&self.secret.0);
        hasher.update(&self.requester_nonce.0);
        hasher.update(&self.sender_nonce.0);

        // Eight bytes make twelve whole characters.
        let code = base32(&hasher.finalize().as_bytes()[..8], CODE_ALPHABET);
        format!("{}-{}-{}", &code[..4], &code[4..8], &code[8..])
    }
}

/// What the recipient's server sends to ask for a share. Its key is the one
/// the connection proves, never a field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerRequest {
    pub secret: ShareSecret,
    /// To the nonce that a `PeerReveal` shows later.
    pub commitment: ShareCommitment,
    /// The same when this user of the requester's server opens the link again.
    pub asker: ShareAsker,
    /// What the requester calls themself. Nothing checks it.
    #[serde(default)]
    pub name: Option<String>,
}

/// What the recipient's server sends once it has kept the sender's nonce.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerReveal {
    pub nonce: ShareNonce,
}

/// What the sender's server answers. A variant this version does not know
/// fails to decode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PeerReply {
    /// The secret is right. A server that asks again gets the same nonce for as long as
    /// its request is kept, which a request of the same `ShareAsker` with another
    /// commitment ends. After that the old commitment gets a new nonce too.
    Nonce(ShareNonce),
    /// The sender has not approved yet. The stream stays open.
    Waiting,
    Copy(SharedCopy),
    /// The one answer to every refusal, so a peer learns nothing from it.
    Unavailable,
}

/// The recipient's server stored the copy, so the share is used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerReceipt {}

/// Who wrote a shared message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    User,
    Assistant,
}

/// Where a share the caller made stands.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    strum::EnumString,
    strum::IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ShareState {
    /// Nobody is approved yet.
    Open,
    /// Only the approved key may fetch it.
    Bound,
    Delivered,
    Cancelled,
    Expired,
    #[serde(other)]
    Unknown,
}

/// Where a share the caller opened stands.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    strum::EnumString,
    strum::IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum IncomingState {
    /// The sender has not approved yet, or their server is not reached.
    Waiting,
    /// The copy is here to add or discard.
    Ready,
    Unavailable,
    /// The caller added it to their chats. Only `OpenShare` says so, for a link
    /// that is opened again.
    Added,
    #[serde(other)]
    Unknown,
}

/// Why a share the caller opened has no copy.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    strum::EnumString,
    strum::IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum IncomingRefusal {
    /// The sender's server has nothing for the caller: the link is wrong, used,
    /// cancelled or refused, or its time is over. It never says which.
    Unavailable,
    /// The copy came, and is longer than a chat can be to be added.
    TooLong,
    /// The copy came, and its text is too hard to check.
    TooComplex,
    /// The copy came, and has no text.
    NoText,
    #[serde(other)]
    Unknown,
}

/// Why a server can make no share link: they start with its public address.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    strum::EnumString,
    strum::IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum AddressProblem {
    /// It has none.
    Missing,
    /// It is no plain https address, as `ShareAddress` reads one.
    NotHttps,
    /// Cloudflare publishing set it before there were share links, and lets only
    /// webhooks through until the owner publishes again.
    PublishAgain,
    #[serde(other)]
    Unknown,
}

/// Names the exact text of a `SharePreview`, so that `MakeShare` shares what the
/// user saw and nothing newer. Only the server that made it reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CopyDigest(pub String);

ffi_structs! {
    /// What `MakeShare` would send of a chat now.
    pub struct SharePreview {
        pub copy: SharedCopy,
        pub digest: CopyDigest,
        /// Why `MakeShare` would refuse it; `None` when the server can make links.
        pub no_address: Option<NoShareAddress>,
    }

    /// What keeps a server from making share links.
    pub struct NoShareAddress {
        pub problem: AddressProblem,
        /// Whether the caller may set the server's public address.
        pub can_set: bool,
    }

    /// The text of a chat, as it is sent.
    pub struct SharedCopy {
        pub title: String,
        pub messages: Vec<SharedText>,
    }

    pub struct SharedText {
        pub from: Speaker,
        pub text: String,
        /// In milliseconds since the Unix epoch.
        pub sent_at: i64,
    }

    /// A share the caller made.
    pub struct MadeShare {
        pub id: Uuid,
        pub session_id: Uuid,
        pub title: String,
        /// The web link, only in the reply to `MakeShare`: the server keeps
        /// no copy of its secret.
        pub url: Option<SecretText>,
        pub state: ShareState,
        /// The whole copy went out to the approved server. It can have it, though
        /// the share is not `Delivered`.
        pub copy_sent: bool,
        /// In milliseconds since the Unix epoch.
        pub expires_at: i64,
    }

    /// A server that waits for the caller to approve it.
    pub struct ShareRequest {
        /// It names one code. A requester that starts over gets another.
        pub id: Uuid,
        /// Stays when the requester starts over, so an app shows the new request in
        /// place of the old one.
        pub card: Uuid,
        pub share_id: Uuid,
        pub title: String,
        /// The code of the `ShareHandshake`, to compare with the requester.
        pub code: String,
        /// The name the requester gave, which nothing checks.
        pub claimed_name: Option<String>,
        /// The name the caller saved this key under.
        pub person: Option<String>,
    }

    /// A key the caller saved under a name.
    pub struct SharePerson {
        pub id: Uuid,
        pub name: String,
    }

    /// A share the caller opened from someone's link.
    pub struct IncomingShare {
        pub id: Uuid,
        /// The code of the `ShareHandshake`, which the sender sees too. `None` until
        /// their server answered. It changes if that server starts over.
        pub code: Option<String>,
        pub state: IncomingState,
        /// The title of the copy, once `Ready`.
        pub title: Option<String>,
        /// The copy, once `Ready`: in the reply to `OpenShare`, and in the one
        /// share that `ListIncomingShares` names.
        pub copy: Option<SharedCopy>,
        /// The copy is long: once added, the assistant starts with only its newest
        /// part, and reads the rest when it needs it. For `Ready` and `Added`.
        pub newest_only: bool,
        /// Why there is no copy, once `Unavailable`.
        pub refusal: Option<IncomingRefusal>,
        /// The name the caller saved the sender's key under.
        pub from: Option<String>,
    }
}
