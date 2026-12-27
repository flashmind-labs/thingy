//! The bar's window: showing it on the screen under the mouse, sizing it to
//! the page, and handing focus back when it hides.

use crate::{
    error::{CommandError, Result},
    notices::notify,
    thingy::{Service, Thingy},
    voice::{Voice, avatar},
};
use std::{sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, Runtime, WebviewWindow};

pub(crate) const LABEL: &str = "bar";
const WIDTH: f64 = 680.0;
const MIN_HEIGHT: f64 = 64.0;
/// Share of the screen's height the bar may grow to.
const MAX_SHARE: f64 = 0.7;
/// Where the bar's top sits, as a share of the screen's height.
const TOP: f64 = 0.22;

/// How wide live mode's panel is, how far from the screen's edges, and the
/// share of the screen's height it may grow to.
const PANEL_WIDTH: f64 = 360.0;
const PANEL_MARGIN: f64 = 16.0;
const PANEL_SHARE: f64 = 0.6;

/// Whether the bar is live mode's panel now: small, in the lower right
/// corner, and up while the user works in other apps.
pub fn is_panel<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<Arc<Voice>>()
        .is_some_and(|voice| voice.is_watching())
}

/// Where a panel `height` logical pixels tall goes in `area`, a screen's
/// position and size in physical pixels: its lower right corner.
fn panel_at(
    (x, y): (i32, i32),
    (width, height): (u32, u32),
    scale: f64,
    panel_height: f64,
) -> PhysicalPosition<i32> {
    let right = f64::from(x) + f64::from(width) - (PANEL_WIDTH + PANEL_MARGIN) * scale;
    let bottom = f64::from(y) + f64::from(height) - (panel_height + PANEL_MARGIN) * scale;
    PhysicalPosition::new(right.round() as i32, bottom.round() as i32)
}

fn window<R: Runtime>(app: &AppHandle<R>) -> Option<WebviewWindow<R>> {
    app.get_webview_window(LABEL)
}

/// Shows the bar on the screen under the mouse, or hides it if it is open.
pub fn toggle<R: Runtime>(app: &AppHandle<R>) {
    let Some(bar) = window(app) else { return };
    if bar.is_visible().unwrap_or(false) {
        dismiss(app);
    } else {
        show(app, None);
    }
}

/// Shows the bar, with the avatar beside it. Live mode stays in the
/// avatar's pill at the top of the screen. `view` asks the page to open a
/// view, such as "link".
pub fn show<R: Runtime>(app: &AppHandle<R>, view: Option<&str>) {
    show_with(app, view, Duration::ZERO);
}

/// Shows the bar for a click on the avatar. The avatar joins it once a
/// second click, which would make a double click, can no longer come.
pub fn show_for_avatar<R: Runtime>(app: &AppHandle<R>) {
    show_with(app, None, avatar::double_click_interval());
}

fn show_with<R: Runtime>(app: &AppHandle<R>, view: Option<&str>, join_after: Duration) {
    let Some(bar) = window(app) else { return };

    let at = place(app, &bar).unwrap_or_else(|e| {
        log::warn!("placing the bar: {e}");
        None
    });

    let _ = bar.show();
    activate();
    let _ = bar.set_focus();

    if let Some(thingy) = app.try_state::<Arc<Thingy>>()
        && let Some(session) = thingy.session()
    {
        notify::dismiss_session(app, &session);
    }

    let _ = app.emit_to(LABEL, "bar-shown", view);
    // The robot joins a bar already up, not live mode's panel.
    if !is_panel(app) {
        avatar::bar_opened(app, at, join_after);
    }
}

/// Makes Thingy the active app, so the bar it shows gets the keyboard. A
/// tray app opened from a hotkey is otherwise left behind the app in front:
/// the bar shows but typing and Escape still go there.
#[cfg(target_os = "macos")]
fn activate() {
    use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
    // macOS 14 and later ignore IgnoringOtherApps and activate on the
    // user's keypress anyway; 13 needs it.
    #[allow(deprecated)]
    let options = NSApplicationActivationOptions::ActivateAllWindows
        | NSApplicationActivationOptions::ActivateIgnoringOtherApps;
    if !NSRunningApplication::currentApplication().activateWithOptions(options) {
        log::warn!("macOS did not make Thingy the active app");
    }
}

#[cfg(not(target_os = "macos"))]
fn activate() {}

/// Whether the bar has the keyboard.
pub fn is_focused<R: Runtime>(app: &AppHandle<R>) -> bool {
    window(app)
        .and_then(|w| w.is_focused().ok())
        .unwrap_or(false)
}

/// Whether the bar is on screen.
pub fn is_open<R: Runtime>(app: &AppHandle<R>) -> bool {
    window(app)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

/// Hides the bar and tells its page, which stops what it follows on
/// screen (WKWebView may still report a hidden window as visible).
pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    if let Some(bar) = window(app) {
        let _ = bar.hide();
        let _ = app.emit_to(LABEL, "bar-hidden", ());
        avatar::bar_hidden(app);

        // Live mode never watches unseen: without its panel the avatar shows it.
        if let Some(voice) = app.try_state::<Arc<Voice>>()
            && voice.is_watching()
        {
            voice.minimize();
        }
    }
}

/// How the bar the user is done with hands focus back to the app they were
/// in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandBack {
    /// The bar did not have it, or another of Thingy's windows is up.
    Keep,
    /// Hide Thingy, so the app before comes to the front.
    HideApp,
    /// Only stop being the active app: hiding Thingy would hide the avatar
    /// too.
    Deactivate,
}

/// How focus goes back from the bar: `focused` when it had it, `others`
/// when another of Thingy's windows is up, `avatar` when the avatar is.
fn hand_back(focused: bool, others: bool, avatar: bool) -> HandBack {
    if !focused || others {
        HandBack::Keep
    } else if avatar {
        HandBack::Deactivate
    } else {
        HandBack::HideApp
    }
}

/// Hides the bar the user is done with. It took focus when it opened, so
/// focus goes back to the app the user was in, unless another window is
/// still up. The avatar stays up.
pub(crate) fn dismiss<R: Runtime>(app: &AppHandle<R>) {
    let focused = window(app).is_some_and(|bar| bar.is_focused().unwrap_or(false));
    hide(app);
    let shown = |w: &WebviewWindow<R>| w.is_visible().unwrap_or(false);
    let windows = app.webview_windows();
    let others = windows
        .values()
        .any(|w| ![LABEL, avatar::LABEL].contains(&w.label()) && shown(w));
    let avatar = windows.get(avatar::LABEL).is_some_and(shown);

    match hand_back(focused, others, avatar) {
        HandBack::Keep => {}
        HandBack::HideApp => give_back_focus(app),
        HandBack::Deactivate => {
            if let Err(e) = app.run_on_main_thread(deactivate) {
                log::warn!("handing focus back: {e}");
            }
        }
    }
}

/// Hides the bar as live mode starts: live mode shows in the avatar's pill,
/// not in the bar. Focus goes back to the app the user was in, with
/// Thingy's other windows, the avatar among them, left up.
pub fn put_away<R: Runtime>(app: &AppHandle<R>) {
    let focused = is_focused(app);
    hide(app);

    if focused && let Err(e) = app.run_on_main_thread(deactivate) {
        log::warn!("handing focus back: {e}");
    }
}

#[cfg(target_os = "macos")]
fn deactivate() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;

    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).deactivate();
    }
}

#[cfg(not(target_os = "macos"))]
fn deactivate() {}

#[cfg(target_os = "macos")]
fn give_back_focus<R: Runtime>(app: &AppHandle<R>) {
    if let Err(e) = app.hide() {
        log::warn!("handing focus back: {e}");
    }
}

#[cfg(not(target_os = "macos"))]
fn give_back_focus<R: Runtime>(_: &AppHandle<R>) {}

fn place<R: Runtime>(
    app: &AppHandle<R>,
    bar: &WebviewWindow<R>,
) -> tauri::Result<Option<PhysicalPosition<i32>>> {
    place_at_top(app, bar, WIDTH)
}

/// Puts `window`, `width` logical pixels wide, where the bar opens: centred
/// on the screen under the mouse, near its top. Returns where its top left
/// corner went, in physical pixels.
fn place_at_top<R: Runtime>(
    app: &AppHandle<R>,
    window: &WebviewWindow<R>,
    width: f64,
) -> tauri::Result<Option<PhysicalPosition<i32>>> {
    let cursor = app.cursor_position()?;
    let monitor = match app.monitor_from_point(cursor.x, cursor.y)? {
        Some(monitor) => monitor,
        None => match window.primary_monitor()? {
            Some(monitor) => monitor,
            None => return Ok(None),
        },
    };
    let area = monitor.work_area();
    let scale = monitor.scale_factor();

    if window.label() == LABEL && is_panel(app) {
        let height = f64::from(window.outer_size()?.height) / scale;
        let at = panel_at(area.position.into(), area.size.into(), scale, height);
        window.set_position(at)?;
        return Ok(Some(at));
    }

    let width = width * scale;
    let x = f64::from(area.position.x) + (f64::from(area.size.width) - width) / 2.0;
    let y = f64::from(area.position.y) + f64::from(area.size.height) * TOP;
    let at = PhysicalPosition::new(x.round() as i32, y.round() as i32);
    window.set_position(at)?;
    Ok(Some(at))
}

/// Sets the bar's height to fit the page, within the screen. Its window is `room` tall: more than
/// the bar while a menu floats past its bottom edge.
fn resize<R: Runtime>(app: &AppHandle<R>, height: f64, room: f64) -> tauri::Result<()> {
    let Some(bar) = window(app) else {
        return Ok(());
    };
    if is_panel(app)
        && let Some(monitor) = bar.current_monitor()?
    {
        let (area, scale) = (monitor.work_area(), monitor.scale_factor());
        let max = f64::from(area.size.height) / scale * PANEL_SHARE;
        let height = height.clamp(MIN_HEIGHT, max);
        fit_blur(&bar, height);
        bar.set_size(LogicalSize::new(PANEL_WIDTH, height))?;
        // It grows up from its corner.
        return bar.set_position(panel_at(
            area.position.into(),
            area.size.into(),
            scale,
            height,
        ));
    }

    let max = match bar.current_monitor()? {
        Some(monitor) => {
            f64::from(monitor.work_area().size.height) / monitor.scale_factor() * MAX_SHARE
        }
        None => 600.0,
    };
    fit_blur(&bar, height.clamp(MIN_HEIGHT, max));
    bar.set_size(LogicalSize::new(WIDTH, room.clamp(MIN_HEIGHT, max)))
}

/// Keeps the blur behind the bar `height` tall from the window's top, whatever size the window
/// takes: the rest of the window stays clear.
#[cfg(target_os = "macos")]
fn fit_blur<R: Runtime>(bar: &WebviewWindow<R>, height: f64) {
    use objc2_app_kit::NSAutoresizingMaskOptions as Resizing;

    /// The tag window-vibrancy gives the blur it adds.
    const BLUR: isize = 91_376_254;

    on_ns_window(bar, move |window| {
        let Some(blur) = window.contentView().and_then(|view| view.viewWithTag(BLUR)) else {
            return;
        };
        // SAFETY: the blur's parent view is alive while the blur is in it, on the main thread.
        let Some(parent) = (unsafe { blur.superview() }) else {
            return;
        };

        let mut frame = parent.bounds();
        let flipped = parent.isFlipped();
        if !flipped {
            frame.origin.y += frame.size.height - height;
        }
        frame.size.height = height;

        // The window resizes later: only the gap under the blur takes the change.
        let below = if flipped {
            Resizing::ViewMaxYMargin
        } else {
            Resizing::ViewMinYMargin
        };
        blur.setAutoresizingMask(Resizing::ViewWidthSizable | below);
        blur.setFrame(frame);
    });
}

#[cfg(not(target_os = "macos"))]
fn fit_blur<R: Runtime>(_: &WebviewWindow<R>, _: f64) {}

/// Runs `with` on the bar's native window, on the main thread.
#[cfg(target_os = "macos")]
fn on_ns_window<R: Runtime>(
    bar: &WebviewWindow<R>,
    with: impl FnOnce(&objc2_app_kit::NSWindow) + Send + 'static,
) {
    let window = bar.clone();
    let ran = bar.run_on_main_thread(move || match window.ns_window() {
        // SAFETY: Tauri's pointer is the live NSWindow of `window`, held here, on the main thread.
        Ok(ns_window) => with(unsafe { &*ns_window.cast::<objc2_app_kit::NSWindow>() }),
        Err(e) => log::warn!("the bar's native window: {e}"),
    });

    if let Err(e) = ran {
        log::warn!("the bar's native window: {e}");
    }
}

/// `height` and `room` are the page's, so the window takes them zoomed.
#[tauri::command]
pub fn resize_bar(
    app: AppHandle,
    thingy: Service<'_>,
    height: f64,
    room: f64,
) -> Result<(), CommandError> {
    let zoom = thingy.zoom().factor();
    Ok(resize(&app, height * zoom, room * zoom)?)
}

/// macOS keeps the shadow of what a clear window drew before; this has it look again.
#[tauri::command]
pub fn redraw_bar_shadow(app: AppHandle) {
    #[cfg(target_os = "macos")]
    if let Some(bar) = window(&app) {
        on_ns_window(&bar, |window| window.invalidateShadow());
    }

    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

#[tauri::command]
pub fn hide_bar(app: AppHandle) {
    dismiss(&app);
}
