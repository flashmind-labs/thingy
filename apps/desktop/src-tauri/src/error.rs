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

impl From<tauri::Error> for DesktopError {
    fn from(e: tauri::Error) -> Self {
        Self::Other(e.into())
    }
}

impl Serialize for DesktopError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

pub type Result<T, E = DesktopError> = std::result::Result<T, E>;

/// What an old server answers a request it does not know.
const UNKNOWN_OP: &str = "unknown op";

/// The server did not know the request.
pub(crate) fn unknown_op(e: &DesktopError) -> bool {
    matches!(e, DesktopError::Api(ApiError::BadRequest { message }) if message.starts_with(UNKNOWN_OP))
}

/// `None` from a server too old to know the request.
pub(crate) fn known<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(found) => Ok(Some(found)),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Whether the server or this account cannot make the request at all.
pub(crate) fn is_unsupported(e: &DesktopError) -> bool {
    matches!(
        e,
        DesktopError::Api(ApiError::BadRequest { .. } | ApiError::Unauthorized {})
    )
}

/// A list the window shows a section of, or `None` when it could not be
/// read; a failure that is not a plain "not here" goes to the log.
pub(crate) fn section<T>(what: &str, result: Result<T>) -> Option<T> {
    match result {
        Ok(listed) => Some(listed),
        Err(DesktopError::NoServer | DesktopError::Unlinked) => None,
        Err(e) if is_unsupported(&e) => None,
        Err(e) => {
            log::warn!("listing {what} for the command center: {e}");
            None
        }
    }
}
