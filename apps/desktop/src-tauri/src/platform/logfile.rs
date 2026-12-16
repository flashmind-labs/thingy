//! The app's log, kept by the core (`platform::logfile`), and the pages'
//! errors written to it.

pub(crate) use thingy_desktop_core::platform::logfile::{dir, start};

/// A page's error is cut to this many characters.
const WEBVIEW_CHARS: usize = 4000;

/// Logs a page's error or diagnostic. Existing callers send errors.
#[tauri::command]
pub fn log_webview(window: tauri::Window, message: String, info: Option<bool>) {
    let message: String = message.chars().take(WEBVIEW_CHARS).collect();
    if info.unwrap_or(false) {
        log::info!(target: "webview", "{}: {message}", window.label());
    } else {
        log::error!(target: "webview", "{}: {message}", window.label());
    }
}
