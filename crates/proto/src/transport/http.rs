//! How the apps reach thingy-server: HTTP, behind a proxy such as Cloudflare
//! that holds TLS, or the same HTTP over iroh (`IROH_ALPN`) for a server
//! with no public address.
//!
//! Each request is `POST /v1/<Request>` (`path`) with the request as its
//! msgpack body. Every message is encoded with field names (`encode`), so a
//! struct gains a field without breaking a reader that does not know it.
//!
//! - A `Call` answers 200 with the reply as the body, or an error status
//!   (`status`) with an `ApiError` body.
//! - A `Stream` answers 200 with frames: each a four-byte big-endian length,
//!   then one tag byte (`OK` or `ERR`) and a msgpack body. The body ends when
//!   the stream does; an `ERR` frame is its last.
//! - A `Duplex` sends its request body as frames too, untagged: the request
//!   first, then each `Up`.
//!
//! An app that sends `ACCEPT_HEADER: zstd` gets a 200's body compressed,
//! which `ENCODING_HEADER: zstd` then says. To a server whose `ServerInfo` has
//! `zstd`, it sends its signed-in requests the same way. A stream is one zstd stream,
//! flushed after each frame so none waits for the next. The headers are not
//! HTTP's own because a proxy rewrites those, and may decode or hold a body.
//!
//! Signing in: the app signs `session_message` with its device key and posts
//! it to `SESSION_PATH`, which answers a `SessionToken` good for
//! `SESSION_TTL`. Every other request sends it as `Authorization: Bearer`. A
//! 401 means the token is missing or stale: get a new one and send again. The
//! key is checked against the account on every request, so a removed key is
//! refused at once (403 with `REFUSED_HEADER`).
//!
//! `EVENTS_PATH` is one long `GET` of untagged `AppEvent` frames: what the
//! user's devices are told, a `Heartbeat` every `HEARTBEAT` so proxies keep it
//! open, and `?after=<id>` resumes after the last `AppEvent::Notice` read.

use crate::{ApiError, Notice, Op, SecretText};
use bytes::{BufMut, Bytes, BytesMut};
use iroh::EndpointId;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io::{self, Write},
    mem,
    time::Duration,
};
use tokio_util::codec::LengthDelimitedCodec;

/// The TCP port the server serves the apps' HTTP on unless its config names
/// another.
pub const SERVER_HTTP_PORT: u16 = 47122;

/// The iroh protocol the server also takes the apps on: each stream of a
/// connection carries one HTTP/1.1 request and its reply, the same ones as
/// over TCP. iroh encrypts the connection, so there is no TLS inside it.
pub const IROH_ALPN: &[u8] = b"thingy-app-http/1";

pub const PREFIX: &str = "/v1/";
/// `GET`: `ServerInfo`, with no sign-in.
pub const SERVER_PATH: &str = "/v1/server";
/// `POST` a `SessionStart`: a `SessionToken`.
pub const SESSION_PATH: &str = "/v1/session";
/// `GET`, signed in: the `AppEvent` stream.
pub const EVENTS_PATH: &str = "/v1/events";
/// `GET`, WebSocket upgrade: multiplexed msgpack calls, streams and events.
pub const WS_PATH: &str = "/v1/ws";
pub const CONTENT_TYPE: &str = "application/msgpack";
/// Which app sends the request (`Platform`).
pub const PLATFORM_HEADER: &str = "thingy-platform";
/// The app's own version, such as "0.1.0 (142)".
pub const VERSION_HEADER: &str = "thingy-version";
/// On a 403 for the key itself: `Refusal`.
pub const REFUSED_HEADER: &str = "thingy-refused";

/// What the app reads replies compressed with: `ZSTD`.
pub const ACCEPT_HEADER: &str = "thingy-accept-encoding";
/// What a body is compressed with; absent when it is not.
pub const ENCODING_HEADER: &str = "thingy-encoding";
pub const ZSTD: &str = "zstd";

const ZSTD_LEVEL: i32 = 3;
/// How far back a stream looks for repeats, as a power of two: 256 KiB, so
/// that thousands of open streams fit in memory.
const STREAM_WINDOW: u32 = 18;
/// The furthest back a compressed body may make its reader look: 8 MiB, so a
/// few bytes cannot ask for more memory.
const MAX_WINDOW: u32 = 23;

/// How long a `SessionToken` is good for.
pub const SESSION_TTL: Duration = Duration::from_secs(60 * 60);
/// How far a `SessionStart`'s clock may be from the server's.
pub const SESSION_SKEW: Duration = Duration::from_secs(5 * 60);
/// The longest the events stream stays quiet; Cloudflare closes a stream
/// idle for about 100 seconds.
pub const HEARTBEAT: Duration = Duration::from_secs(30);
/// The largest frame or body either side takes: eight pictures of 2 MiB and
/// 5 MiB of files in one message.
pub const MAX_FRAME: usize = 24 * 1024 * 1024;

/// Stream frame tags.
pub const OK: u8 = 0;
pub const ERR: u8 = 1;

const SESSION_CONTEXT: &[u8] = b"thingy-session/1\0";

/// The path of request `op`, such as `/v1/ListSessions`.
pub fn path(op: Op) -> String {
    format!("{PREFIX}{op:?}")
}

/// `value` as msgpack with field names.
pub fn encode<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, rmp_serde::encode::Error> {
    rmp_serde::to_vec_named(value)
}

pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, rmp_serde::decode::Error> {
    rmp_serde::from_slice(bytes)
}

/// `body` compressed, or `None` when that saves nothing, as for a picture.
pub fn compressed(body: &[u8]) -> Option<Vec<u8>> {
    zstd::bulk::compress(body, ZSTD_LEVEL)
        .ok()
        .filter(|packed| packed.len() < body.len())
}

/// Compresses the frames of a stream as they come.
pub struct Compressor(zstd::stream::write::Encoder<'static, Vec<u8>>);

impl Compressor {
    pub fn new() -> io::Result<Self> {
        let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), ZSTD_LEVEL)?;
        encoder.window_log(STREAM_WINDOW)?;
        Ok(Self(encoder))
    }

    /// `frame` compressed whole, so the other side can read it at once.
    pub fn push(&mut self, frame: &[u8]) -> io::Result<Bytes> {
        self.0.write_all(frame)?;
        self.0.flush()?;
        Ok(mem::take(self.0.get_mut()).into())
    }
}

/// Reads what `compressed` or `Compressor` wrote, in pieces of any size.
///
/// One piece never makes more than `MAX_FRAME`, as a few bytes can unpack to
/// gigabytes.
pub struct Decompressor(zstd::stream::write::Decoder<'static, Capped>);

/// Takes up to `MAX_FRAME` bytes.
#[derive(Default)]
struct Capped(Vec<u8>);

impl Write for Capped {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.len() + bytes.len() > MAX_FRAME {
            return Err(io::Error::other("a compressed body is too large"));
        }

        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Decompressor {
    pub fn new() -> io::Result<Self> {
        let mut decoder = zstd::stream::write::Decoder::new(Capped::default())?;
        decoder.window_log_max(MAX_WINDOW)?;
        Ok(Self(decoder))
    }

    /// What `piece` completes, maybe nothing yet.
    pub fn push(&mut self, piece: &[u8]) -> io::Result<Bytes> {
        self.0.write_all(piece)?;
        self.0.flush()?;
        Ok(mem::take(&mut self.0.get_mut().0).into())
    }
}

/// Frames as both sides cut them: a four-byte length, then the frame.
pub fn codec() -> LengthDelimitedCodec {
    LengthDelimitedCodec::builder()
        .max_frame_length(MAX_FRAME)
        .new_codec()
}

/// `body` with its length in front, as `codec` reads it.
pub fn length_prefixed(body: &[u8]) -> Bytes {
    let mut out = BytesMut::with_capacity(4 + body.len());
    // A frame never reaches 4 GiB: `MAX_FRAME` refuses it long before.
    out.put_u32(u32::try_from(body.len()).unwrap_or(u32::MAX));
    out.put_slice(body);
    out.freeze()
}

/// One stream frame: `tag`, then `body`, length first.
pub fn tagged(tag: u8, body: &[u8]) -> Bytes {
    let mut framed = Vec::with_capacity(1 + body.len());
    framed.push(tag);
    framed.extend_from_slice(body);
    length_prefixed(&framed)
}

/// The HTTP status an `ApiError` answers with.
pub fn status(error: &ApiError) -> u16 {
    match error {
        ApiError::BadRequest { .. } => 400,
        ApiError::Unauthorized {} => 403,
        ApiError::NotFound {} => 404,
        ApiError::Conflict { .. } => 409,
        ApiError::Internal {} => 500,
    }
}

/// Why the server refuses the key itself, not one request.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    thiserror::Error,
    strum::AsRefStr,
    strum::IntoStaticStr,
    strum::EnumString,
)]
pub enum Refusal {
    /// The account removed this key.
    #[error("this device was removed from the account")]
    #[strum(serialize = "revoked")]
    Revoked,
    /// A single-user server's key that is not one of its owner's. The owner
    /// links more devices with `LinkDevice`.
    #[error("this server is someone else's")]
    #[strum(serialize = "not-invited")]
    NotInvited,
}

/// What `SERVER_PATH` says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    /// The server's key, as link offers name it.
    pub id: String,
    /// Whether the server had hosted sign-in, which was removed: always
    /// false now, kept for released apps that read it.
    pub login: bool,
    /// Whether it reads requests compressed with zstd; false from servers
    /// before that.
    #[serde(default)]
    pub zstd: bool,
}

/// Asks for a session token: `signature` is the device key's over
/// `session_message`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStart {
    /// The device's key.
    pub key: String,
    /// Seconds since the Unix epoch.
    pub at: u64,
    #[serde(with = "serde_bytes")]
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionToken {
    pub token: SecretText,
    /// Seconds from now.
    pub expires_in: u64,
}

/// What a device signs to get a session token from `server`.
pub fn session_message(server: &EndpointId, key: &EndpointId, at: u64) -> Vec<u8> {
    let mut message = SESSION_CONTEXT.to_vec();
    message.extend_from_slice(server.as_bytes());
    message.extend_from_slice(key.as_bytes());
    message.extend_from_slice(&at.to_be_bytes());
    message
}

wire_enum! {
    /// One frame of the events stream:
    ///
    /// - `Resume`, first on each stream: the notice this one follows on
    ///   from, for `?after=` on the next, even when no notice came.
    /// - `Updated`, second and whenever it moves: the user's newest update
    ///   id; call `GetUpdates` from the last one read.
    /// - `Notice`, one for this device. `id` grows. Boxed, as the other
    ///   events are a few bytes.
    /// - `Heartbeat`: every `HEARTBEAT`, so a proxy keeps the stream open.
    #[derive(Debug, Clone, PartialEq)]
    pub enum AppEvent {
        0 Notice { id: i64, notice: Box<Notice> }
        1 Updated { last: i64 }
        2 Heartbeat {}
        3 Resume { after: i64 }
    }
}

#[cfg(test)]
#[path = "../tests/transport_http.rs"]
mod tests;
