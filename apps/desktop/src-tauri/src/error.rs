use serde::{Serialize, Serializer};
use std::fmt;
use thingy_proto::ApiError;

pub use thingy_desktop_core::error::{DesktopError, Result, known, unknown_op};

/// The error of a command that also uses Tauri: the window sees the same
/// text either way.
#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    #[error(transparent)]
    Core(#[from] DesktopError),
    #[error("{}", Chain(.0))]
    Tauri(#[from] tauri::Error),
}

impl From<anyhow::Error> for CommandError {
    fn from(e: anyhow::Error) -> Self {
        Self::Core(e.into())
    }
}

impl Serialize for CommandError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

/// An error and every cause under it, joined by ": ", as `anyhow` writes
/// them with `{:#}`.
struct Chain<'a>(&'a (dyn std::error::Error + 'static));

impl fmt::Display for Chain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)?;
        let mut cause = self.0.source();

        while let Some(e) = cause {
            write!(f, ": {e}")?;
            cause = e.source();
        }

        Ok(())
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

#[cfg(test)]
#[path = "tests/error.rs"]
mod tests;
