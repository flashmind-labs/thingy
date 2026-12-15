//! The orb: live mode while the bar is hidden. A small window in the top
//! right corner of the menu bar's screen, or beside the pointer for a voice
//! drive, that stays on top and never takes focus. It follows the same `live` events as the bar; clicking it brings
//! the bar back, and its × cancels the reply or leaves. While the reply
//! waits for an OK, a card under the orb asks, and the window grows to fit
//! it.

use super::LIVE_ENABLED;
use std::sync::{Mutex, PoisonError};
use tauri::{
    AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Runtime, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder,
};

pub const LABEL: &str = "orb";
/// The window's side: the 64 px orb, the × on its corner, and room for its
/// glow and shadow so the window's edge never cuts them off.
const SIZE: f64 = 112.0;
/// Gap to the screen's right edge and to the menu bar. The window's own
/// padding already keeps the orb clear of both.
const MARGIN: f64 = 0.0;
/// Gap between the pointer and the orb beside it, in points.
const POINTER_GAP: f64 = 14.0;

/// Where the pointer was when a drive started, in physical pixels; `None`
/// keeps the orb in the corner.
static POINTER: Mutex<Option<PhysicalPosition<f64>>> = Mutex::new(None);

/// A screen area in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where a window of `size` goes beside the pointer at `pointer`: below and
/// right of it, past `gap`, flipped left or up where it would leave `area`,
/// and kept inside it. All in physical pixels.
pub(crate) fn beside(pointer: (f64, f64), size: (f64, f64), area: Area, gap: f64) -> (f64, f64) {
    let along = |at: f64, len: f64, start: f64, room: f64| {
        let end = start + room;
        let after = at + gap;
        let place = if after + len <= end {
            after
        } else {
            at - gap - len
        };
        place.clamp(start, (end - len).max(start))
    };
    (
        along(pointer.0, size.0, area.x, area.width),
        along(pointer.1, size.1, area.y, area.height),
    )
}

/// Puts the orb beside the pointer from now on when `driving`, else in
/// the corner.
pub fn anchor<R: Runtime>(app: &AppHandle<R>, driving: bool) {
    let pointer = if driving {
        app.cursor_position()
            .inspect_err(|e| log::debug!("finding the pointer: {e}"))
            .ok()
    } else {
        None
    };
    *POINTER.lock().unwrap_or_else(PoisonError::into_inner) = pointer;
}

/// Shows the orb, making its window the first time.
pub fn show<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    if !LIVE_ENABLED {
        return Ok(());
    }

    let orb = match app.get_webview_window(LABEL) {
        Some(orb) => orb,
        None => {
            let builder = crate::navigation::guard(WebviewWindowBuilder::new(
                app,
                LABEL,
                WebviewUrl::App("orb.html".into()),
            ))
            .title("Thingy")
            .inner_size(SIZE, SIZE)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .visible_on_all_workspaces(true)
            .accept_first_mouse(true)
            .focused(false)
            .visible(false);
            builder.build()?
        }
    };
    orb.set_focusable(false)?;
    let size = orb.inner_size()?.to_logical::<f64>(orb.scale_factor()?);
    place(app, &orb, size)?;
    orb.show()
}

/// Sizes the orb's window to `width` by `height`, never smaller than the
/// orb alone, keeping it in the top right corner or beside the pointer.
pub fn fit<R: Runtime>(app: &AppHandle<R>, width: f64, height: f64) -> tauri::Result<()> {
    let Some(orb) = app.get_webview_window(LABEL) else {
        return Ok(());
    };
    let size = LogicalSize::new(width.max(SIZE), height.max(SIZE));
    let now = orb
        .inner_size()?
        .to_logical::<f64>(orb.scale_factor()?)
        .width;
    // Resizing keeps the left edge, so the window moves the other way
    // first: what is past the screen's edge for a moment is never seen.
    if size.width >= now {
        orb.set_size(size)?;
        place(app, &orb, size)
    } else {
        place(app, &orb, size)?;
        orb.set_size(size)
    }
}

/// Hides the orb, if it is up.
pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    if let Some(orb) = app.get_webview_window(LABEL)
        && let Err(e) = orb.hide()
    {
        log::warn!("hiding the orb: {e}");
    }
}

/// Puts the orb, `size` big, beside the pointer a drive started at, or in
/// the top right corner of the screen with the menu bar.
fn place<R: Runtime>(
    app: &AppHandle<R>,
    orb: &WebviewWindow<R>,
    size: LogicalSize<f64>,
) -> tauri::Result<()> {
    let pointer = *POINTER.lock().unwrap_or_else(PoisonError::into_inner);
    let monitor = match pointer {
        Some(at) => app.monitor_from_point(at.x, at.y)?,
        None => None,
    };
    let Some(monitor) = monitor.or(app.primary_monitor()?) else {
        return Ok(());
    };
    let work = monitor.work_area();
    let scale = monitor.scale_factor();
    let area = Area {
        x: f64::from(work.position.x),
        y: f64::from(work.position.y),
        width: f64::from(work.size.width),
        height: f64::from(work.size.height),
    };
    let real: PhysicalSize<f64> = size.to_physical(scale);
    let (x, y) = match pointer {
        Some(at) => beside(
            (at.x, at.y),
            (real.width, real.height),
            area,
            POINTER_GAP * scale,
        ),
        None => (
            area.x + area.width - real.width - MARGIN * scale,
            area.y + MARGIN * scale,
        ),
    };
    orb.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32))
}

#[cfg(test)]
#[path = "../tests/voice_orb.rs"]
mod tests;
