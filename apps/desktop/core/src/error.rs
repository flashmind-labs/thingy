//! The error a desktop call ends with, whose text the app shows.

use serde::{Serialize, Serializer};
use thingy_proto::ApiError;

pub type Result<T, E = DesktopError> = std::result::Result<T, E>;

/// What an old server answers a request it does not know.
const UNKNOWN_OP: &str = "unknown op";
/// How a server says so for a request it is asked for by name.
const NOT_A_REQUEST: &str = " is not a request";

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

/// The server did not know the request.
pub fn unknown_op(e: &DesktopError) -> bool {
    matches!(e, DesktopError::Api(ApiError::BadRequest { message })
        if message.starts_with(UNKNOWN_OP) || message.ends_with(NOT_A_REQUEST))
}

/// `None` from a server too old to know the request.
pub fn known<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(found) => Ok(Some(found)),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// A refusal in the server's own words, without `ApiError`'s in front.
pub fn worded<T>(answer: Result<T>) -> Result<T> {
    match answer {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        answer => answer,
    }
}

/// `worded`, and a `what` gone since it was listed in words the page can show.
pub fn plain<T>(answer: Result<T>, what: &str) -> Result<T> {
    match worded(answer) {
        Err(DesktopError::Api(ApiError::NotFound {})) => Err(DesktopError::BadRequest(format!(
            "That {what} is gone. It may have been deleted elsewhere."
        ))),
        answer => answer,
    }
}

/// Whether the server or this account cannot make the request at all.
pub fn is_unsupported(e: &DesktopError) -> bool {
    matches!(
        e,
        DesktopError::Api(ApiError::BadRequest { .. } | ApiError::Unauthorized {})
    )
}

/// A list the window shows a section of, or `None` when it could not be
/// read; a failure that is not a plain "not here" goes to the log.
pub fn section<T>(what: &str, result: Result<T>) -> Option<T> {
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
