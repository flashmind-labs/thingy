//! Words the user marked in their chats.

use crate::{
    error::{Result, known},
    thingy::Service,
};
use thingy_proto::{AddHighlight, Highlight, ListHighlights, RemoveHighlight};
use uuid::Uuid;

/// Every highlight, newest first; `None` from a server too old to have them.
#[tauri::command]
pub async fn list_highlights(thingy: Service<'_>) -> Result<Option<Vec<Highlight>>> {
    known(thingy.call(ListHighlights {}).await)
}

#[tauri::command]
pub async fn add_highlight(thingy: Service<'_>, highlight: AddHighlight) -> Result<Highlight> {
    thingy.call(highlight).await
}

#[tauri::command]
pub async fn remove_highlight(thingy: Service<'_>, id: Uuid) -> Result<()> {
    thingy.call(RemoveHighlight { id }).await
}
