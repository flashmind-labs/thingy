//! The command center's Cmd+K search, as commands over the core's index
//! (`thingy_desktop_core::palette`); the window ranks it in memory on each
//! keystroke (`palette-rank.ts`).

use crate::{error::Result, thingy::Service};
use std::sync::Arc;
use tauri::{State, ipc::Response};
pub(crate) use thingy_desktop_core::palette::PaletteCache;
use thingy_desktop_core::palette::{Entry, find_text};

/// The chats whose messages hold `query`. The window asks one at a time.
#[tauri::command]
pub async fn center_find_text(thingy: Service<'_>, query: String) -> Result<Vec<Entry>> {
    Ok(find_text(&thingy, &query).await)
}

/// The index as JSON.
#[tauri::command]
pub fn center_palette_index(cache: State<'_, Arc<PaletteCache>>) -> Response {
    Response::new(cache.index())
}

/// The palette opened: read the lists again, without anyone waiting for it.
#[tauri::command]
pub fn center_palette_refresh(cache: State<'_, Arc<PaletteCache>>) {
    cache.refresh();
}
