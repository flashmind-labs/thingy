use serde::{Serialize, Serializer};
use std::fmt;

pub use thingy_desktop_core::error::{DesktopError, Result, unknown_op};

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

#[cfg(test)]
#[path = "tests/error.rs"]
mod tests;
