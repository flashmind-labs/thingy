//! Page zoom (⌘= ⌘- ⌘0): one level for the app, saved with its settings and
//! applied to every window as it loads and whenever it changes. The pages
//! work out the next level and hear "zoom" when it changes.

use crate::thingy::{Service, Thingy, state::Zoom};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::sync::Arc;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri::{AppHandle, Emitter, Manager, Runtime, Webview};
#[cfg(any(target_os = "android", target_os = "ios"))]
use tauri::{AppHandle, Emitter, Runtime, Webview};

/// The saved level, in percent.
#[tauri::command]
pub fn zoom_level(thingy: Service<'_>) -> u16 {
    thingy.zoom().percent()
}

/// Saves `percent` (brought into range) and zooms every window to it.
#[tauri::command]
pub fn set_zoom_level(app: AppHandle, thingy: Service<'_>, percent: u16) -> u16 {
    let zoom = Zoom::new(percent);
    thingy.set_zoom(zoom);
    apply_all(&app, zoom);

    if let Err(e) = app.emit("zoom", zoom.percent()) {
        log::warn!("telling the windows about the zoom: {e}");
    }

    zoom.percent()
}

/// Zooms a webview that just loaded a page to the saved level. Pages that
/// load before the app is set up are zoomed by `apply_saved`.
pub(crate) fn on_load<R: Runtime>(webview: &Webview<R>) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let Some(thingy) = webview.try_state::<Arc<Thingy>>() else {
            return;
        };

        if let Err(e) = webview.set_zoom(thingy.zoom().factor()) {
            log::warn!("zooming {}: {e}", webview.label());
        }
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = webview;
}

/// Zooms every open window to the saved level, once the app is set up.
pub(crate) fn apply_saved(app: &AppHandle, thingy: &Thingy) {
    apply_all(app, thingy.zoom());
}

/// A window that fails keeps its zoom; the others still change.
fn apply_all(app: &AppHandle, zoom: Zoom) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    for (label, window) in app.webview_windows() {
        if let Err(e) = window.set_zoom(zoom.factor()) {
            log::warn!("zooming {label}: {e}");
        }
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = (app, zoom);
}
