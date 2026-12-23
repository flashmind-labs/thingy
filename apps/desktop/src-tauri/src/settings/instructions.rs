//! What the user wrote for the assistant, which the server adds to its
//! system prompt.

use crate::{error::Result, thingy::Service};

/// The saved instructions; `None` from a server too old to have them.
#[tauri::command]
pub async fn custom_instructions(thingy: Service<'_>) -> Result<Option<String>> {
    thingy.custom_instructions().await
}

/// Saves `text` and returns what the server kept.
#[tauri::command]
pub async fn set_custom_instructions(thingy: Service<'_>, text: String) -> Result<String> {
    thingy.set_custom_instructions(text).await
}
