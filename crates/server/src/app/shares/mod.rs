//! Sharing a chat's text with another server.

mod copy;
mod made;

use crate::protocol::{ApiError, ShareSecret};
use iroh::EndpointId;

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
}
