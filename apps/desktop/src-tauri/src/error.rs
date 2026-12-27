use serde::{Serialize, Serializer};

pub use thingy_desktop_core::error::{DesktopError, Result, known, plain, unknown_op, worded};

/// The error of a command that also uses Tauri: the window sees the same
/// text either way.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct CommandError(#[from] DesktopError);

impl From<tauri::Error> for CommandError {
    fn from(e: tauri::Error) -> Self {
        Self(DesktopError::Other(e.into()))
    }
}

impl From<anyhow::Error> for CommandError {
    fn from(e: anyhow::Error) -> Self {
        Self(e.into())
    }
}

impl Serialize for CommandError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}
