//! This computer's key, in a file only the user can read, in the folder
//! Tauri gives the app.

use anyhow::{Context, Result};
use std::{fs, path::PathBuf};
use tauri::{AppHandle, Manager};
pub use thingy_desktop_core::identity::{Identity, computer_name, load_or_create, secret_key};

/// Thingy's folder under Application Support, made on first use.
pub fn data_dir(app: &AppHandle) -> Result<PathBuf> {
    let dir = app.path().app_data_dir()?;
    fs::create_dir_all(&dir).with_context(|| format!("making {}", dir.display()))?;
    Ok(dir)
}

/// Deletes this computer's key and state, so the next launch makes new ones.
pub fn forget(app: &AppHandle) -> Result<()> {
    thingy_desktop_core::identity::forget(&data_dir(app)?)
}
