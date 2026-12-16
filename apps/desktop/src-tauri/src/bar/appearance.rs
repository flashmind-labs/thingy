//! How every window looks: the skin, how much it shows and the sidebar's
//! width, saved with the app's state so the GPUI app reads the same. The
//! pages keep a copy for their first paint and hear "appearance" when it
//! changes.

use crate::thingy::{Service, state::Appearance};
use tauri::{AppHandle, Emitter};

/// The saved appearance. A part the user never picked is null.
#[tauri::command]
pub fn appearance(thingy: Service<'_>) -> Appearance {
    thingy.appearance()
}

/// Saves the parts `change` sets and tells every window.
#[tauri::command]
pub fn set_appearance(app: AppHandle, thingy: Service<'_>, change: Appearance) -> Appearance {
    let appearance = thingy.change_appearance(change);

    if let Err(e) = app.emit("appearance", &appearance) {
        log::warn!("telling the windows about the appearance: {e}");
    }

    appearance
}
