//! The error a desktop call ends with, whose text the app shows.

use serde::{Serialize, Serializer};
use thingy_proto::ApiError;

/// An error a command hands the bar, which shows its text.
#[derive(Debug, thiserror::Error)]
pub enum DesktopError {
    #[error("{0}")]
    Api(#[from] ApiError),
    #[error("not linked to a phone yet")]
    Unlinked,
    #[error("this computer was removed from the account")]
    Revoked,
    /// A call that only a server answers, made with none.
    #[error("no server")]
    NoServer,
    #[error("{0}")]
    BadRequest(String),
    #[error("{0:#}")]
    Other(anyhow::Error),
}

impl From<anyhow::Error> for DesktopError {
    fn from(e: anyhow::Error) -> Self {
        match e.downcast::<ApiError>() {
            Ok(api) => Self::Api(api),
            Err(e) => Self::Other(e),
        }
    }
}

impl Serialize for DesktopError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}
