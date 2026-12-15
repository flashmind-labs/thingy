//! The live panel: a small window at the top of the screen, where the bar
//! opens, that shows live mode while the bar is hidden: what the user says
//! and Thingy's reply, both at once, and a way out. Like the avatar it stays
//! on top and never takes focus, so the app the user works in keeps the
//! keyboard and a click on it leaves live mode running.

use super::avatar;
use crate::{bar, thingy::Thingy};
use std::sync::Arc;
use tauri::{
    AppHandle, LogicalSize, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};

pub const LABEL: &str = "live-panel";
/// The panel's width and its first height, in logical pixels; the page fits
/// the height to its lines.
const WIDTH: f64 = 560.0;
const HEIGHT: f64 = 64.0;
const MAX_HEIGHT: f64 = 160.0;

fn window<R: Runtime>(app: &AppHandle<R>) -> Option<WebviewWindow<R>> {
    app.get_webview_window(LABEL)
}

/// Makes the panel's window, hidden, so its page is listening by the time
/// the bar hides. Live mode calls this as it starts.
pub fn prepare<R: Runtime>(app: &AppHandle<R>) {
    if window(app).is_none()
        && let Err(e) = build(app)
    {
        log::warn!("making the live panel: {e}");
    }
}

/// Shows the panel on the screen under the mouse, without focus.
pub fn show<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let panel = match window(app) {
        Some(panel) => panel,
        None => build(app)?,
    };
    panel.set_focusable(false)?;
    let zoom = app
        .try_state::<Arc<Thingy>>()
        .map_or(1.0, |thingy| thingy.zoom().factor());
    bar::place_at_top(app, &panel, WIDTH * zoom)?;
    panel.show()?;
    avatar::panel_shown(app, true);
    Ok(())
}

/// Hides the panel: live mode ended, or the bar shows it.
pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    let Some(panel) = window(app) else { return };

    if let Err(e) = panel.hide() {
        log::warn!("hiding the live panel: {e}");
    }

    avatar::panel_shown(app, false);
}

/// Whether the panel is on screen.
pub fn is_open<R: Runtime>(app: &AppHandle<R>) -> bool {
    window(app)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

/// Sets the panel's height to its page's, `height` logical pixels already
/// zoomed by `zoom`.
pub fn fit<R: Runtime>(app: &AppHandle<R>, height: f64, zoom: f64) -> tauri::Result<()> {
    let Some(panel) = window(app) else {
        return Ok(());
    };
    panel.set_size(LogicalSize::new(
        WIDTH * zoom,
        height.clamp(1.0, MAX_HEIGHT * zoom),
    ))
}

fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<WebviewWindow<R>> {
    let panel = crate::navigation::guard(WebviewWindowBuilder::new(
        app,
        LABEL,
        WebviewUrl::App("live-panel.html".into()),
    ))
    .title("Thingy")
    .inner_size(WIDTH, HEIGHT)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .resizable(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible_on_all_workspaces(true)
    .accept_first_mouse(true)
    .focused(false)
    .visible(false)
    .build()?;
    panel.set_focusable(false)?;
    avatar::over_full_screen(&panel);
    Ok(panel)
}
