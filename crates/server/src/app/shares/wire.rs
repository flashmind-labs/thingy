//! The frames two servers exchange: a four-byte big-endian length, then
//! msgpack with field names.

use super::copy::MAX_COPY_BYTES;
use crate::protocol::desktop::write_frame;
use iroh::endpoint::{Connection, SendStream};
use serde::{Serialize, de::DeserializeOwned};
use std::{io, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    time::timeout,
};

/// The largest request or receipt: a secret and a name fit many times over.
pub(super) const MAX_REQUEST_BYTES: usize = 4 * 1024;
/// Room for the name of the reply around a copy.
const REPLY_WRAPPER_BYTES: usize = 64;
/// The largest reply.
pub(super) const MAX_REPLY_BYTES: usize = MAX_COPY_BYTES + REPLY_WRAPPER_BYTES;
/// How long one message may take to pass: a whole copy at 60 kbit/s.
pub(super) const TRANSFER_WAIT: Duration = Duration::from_secs(10 * 60);

/// Why a frame did not pass. It says nothing the other server chose, such as
/// what a frame held or why it closed: errors are logged.
#[derive(Debug, thiserror::Error)]
pub(super) enum FrameError {
    /// The connection went away, or was too slow.
    #[error("the connection was lost")]
    Lost,
    #[error("a message was over its limit")]
    TooLarge,
    #[error("a message could not be read")]
    Unreadable,
}

impl From<io::Error> for FrameError {
    fn from(_: io::Error) -> Self {
        Self::Lost
    }
}

/// Sends one frame. It may wait as long as the caller lets it.
pub(super) async fn send_frame<T: Serialize>(
    send: &mut SendStream,
    value: &T,
) -> Result<(), FrameError> {
    Ok(write_frame(send, value).await?)
}

/// Reads one frame of at most `limit` bytes. The length is checked first, and
/// memory grows only as bytes arrive. It waits for a frame to start as long as
/// the caller lets it.
pub(super) async fn read_frame<T: DeserializeOwned>(
    input: &mut (impl AsyncRead + Unpin),
    limit: usize,
) -> Result<T, FrameError> {
    let len = input.read_u32().await?;

    if usize::try_from(len).map_or(true, |len| len > limit) {
        return Err(FrameError::TooLarge);
    }

    let mut bytes = Vec::new();
    timeout(
        TRANSFER_WAIT,
        input.take(u64::from(len)).read_to_end(&mut bytes),
    )
    .await
    .map_err(|_| FrameError::Lost)??;

    if bytes.len() as u64 != u64::from(len) {
        return Err(FrameError::Lost);
    }

    rmp_serde::from_slice(&bytes).map_err(|_| FrameError::Unreadable)
}

/// Waits until the other server closes `connection` or opens another stream
/// on it. A share takes one stream, so a second one is a reason to stop: it
/// would only fill memory.
pub(super) async fn ended(connection: &Connection) {
    tokio::select! {
        _ = connection.accept_bi() => {}
        _ = connection.accept_uni() => {}
    }
}
