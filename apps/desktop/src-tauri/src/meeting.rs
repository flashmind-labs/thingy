//! Meeting notes in the Tauri app: the core's
//! (`thingy_desktop_core::meeting`), with a small window over the call.

use crate::center;
use std::{collections::BTreeMap, sync::Arc};
#[cfg(target_os = "macos")]
use std::{
    ptr::NonNull,
    sync::{Mutex, MutexGuard, PoisonError},
};
use tauri::{AppHandle, Manager, State, WebviewWindow};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri::{LogicalSize, PhysicalPosition};
use thingy_desktop_core::meeting::{MeetingView, Meetings, Shell};
use uuid::Uuid;

pub(crate) const LABEL: &str = "meeting";
#[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
const WIDTH: f64 = 368.0;
/// Its height until the page says how much it needs.
#[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
const HEIGHT: f64 = 220.0;
/// Space between the panel and the screen's edges.
#[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
const MARGIN: f64 = 16.0;
/// The most of the screen's height the panel takes.
#[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
const SHARE: f64 = 0.7;

#[cfg(target_os = "macos")]
#[derive(Default)]
pub(crate) struct MeetingDrag(Mutex<DragState>);

#[cfg(target_os = "macos")]
#[derive(Default)]
struct DragState {
    press: Option<Press>,
    /// Height asked for while a drag moves the window, applied on release.
    pending_height: Option<f64>,
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
struct Press {
    mouse: (f64, f64),
    origin: (f64, f64),
    /// Set once the page confirms the press was not on an interactive control.
    allowed: bool,
}

#[cfg(target_os = "macos")]
impl MeetingDrag {
    fn lock(&self) -> MutexGuard<'_, DragState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn defer_fit(&self, height: f64) -> bool {
        let mut state = self.lock();

        if (objc2_app_kit::NSEvent::pressedMouseButtons() & 1) == 0 {
            state.press = None;
            state.pending_height = None;
            return false;
        }

        if state.press.is_some_and(|press| press.allowed) {
            state.pending_height = Some(height);
            return true;
        }

        false
    }
}

pub(crate) struct AppShell(pub(crate) AppHandle);

impl Shell for AppShell {
    fn hide_panel(&self) {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if let Some(panel) = self.0.get_webview_window(LABEL)
            && let Err(e) = panel.hide()
        {
            log::warn!("hiding the meeting: {e}");
        }
    }

    fn open_chat(&self, chat: Uuid) {
        let app = self.0.clone();
        let opened = self.0.run_on_main_thread(move || {
            let target = center::CenterTarget::Chat {
                session: Some(chat),
                bot_id: None,
                panel: None,
                code: None,
            };

            if let Err(e) = center::open_on(&app, &app.state::<center::Pending>(), target) {
                log::warn!("opening the meeting's notes: {e:?}");
            }
        });

        if let Err(e) = opened {
            log::warn!("opening the meeting's notes: {e}");
        }
    }
}

/// The panel, made the first time a meeting needs it.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn panel(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    use tauri::{WebviewUrl, WebviewWindowBuilder};

    if let Some(panel) = app.get_webview_window(LABEL) {
        return Ok(panel);
    }

    let panel = crate::navigation::guard(WebviewWindowBuilder::new(
        app,
        LABEL,
        WebviewUrl::App("meeting.html".into()),
    ))
    .title("Meeting notes")
    .inner_size(WIDTH, HEIGHT)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .resizable(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible_on_all_workspaces(true)
    // Keeps it out of a shared screen where macOS and the call app honour
    // that; not all do, so the app does not promise it.
    .content_protected(true)
    .accept_first_mouse(true)
    .focused(false)
    .visible(false)
    .build()?;
    #[cfg(target_os = "macos")]
    install_drag(app, &panel)?;
    place(&panel, HEIGHT, true)?;
    Ok(panel)
}

/// Tracks drags on macOS natively so moving the panel works on trackpads and
/// while another app holds focus in the call.
#[cfg(target_os = "macos")]
fn install_drag(app: &AppHandle, panel: &WebviewWindow) -> tauri::Result<()> {
    use block2::RcBlock;
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventType, NSWindow};

    let drag = app.state::<Arc<MeetingDrag>>().inner().clone();
    let web = panel.clone();
    panel.run_on_main_thread(move || {
        let Ok(raw) = web.ns_window() else { return };
        // SAFETY: Tauri owns this live NSWindow on the main thread.
        let window = unsafe { &*raw.cast::<NSWindow>() };
        let number = window.windowNumber();
        let tracked = web.clone();
        let handler = RcBlock::new(move |ptr: NonNull<NSEvent>| {
            // SAFETY: AppKit keeps the event alive throughout the local callback.
            let event = unsafe { ptr.as_ref() };

            match event.r#type() {
                NSEventType::LeftMouseDown if event.windowNumber() == number => {
                    if let Ok(raw) = tracked.ns_window() {
                        // SAFETY: Tauri owns this live NSWindow on the main thread.
                        let window = unsafe { &*raw.cast::<NSWindow>() };
                        let mouse = NSEvent::mouseLocation();
                        let origin = window.frame().origin;
                        drag.lock().press = Some(Press {
                            mouse: (mouse.x, mouse.y),
                            origin: (origin.x, origin.y),
                            allowed: false,
                        });
                    }
                }
                NSEventType::LeftMouseDragged => {
                    let pressed = (NSEvent::pressedMouseButtons() & 1) != 0;
                    let active = if pressed {
                        drag.lock().press.filter(|press| press.allowed)
                    } else {
                        None
                    };

                    if let Some(press) = active {
                        if let Ok(raw) = tracked.ns_window() {
                            // SAFETY: Tauri owns this live NSWindow on the main thread.
                            let window = unsafe { &*raw.cast::<NSWindow>() };
                            move_to(window, press);
                        }
                    } else if !pressed {
                        finish_drag(&drag, &tracked);
                    }
                }
                NSEventType::LeftMouseUp => {
                    finish_drag(&drag, &tracked);
                }
                _ => {}
            }

            ptr.as_ptr()
        });
        let mask =
            NSEventMask::LeftMouseDown | NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp;
        // SAFETY: AppKit copies the block and invokes it on the main thread.
        let _ = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &handler) };
    })
}

#[cfg(target_os = "macos")]
fn move_to(window: &objc2_app_kit::NSWindow, press: Press) {
    use objc2_app_kit::NSEvent;
    use objc2_foundation::NSPoint;

    let mouse = NSEvent::mouseLocation();
    window.setFrameOrigin(NSPoint::new(
        press.origin.0 + mouse.x - press.mouse.0,
        press.origin.1 + mouse.y - press.mouse.1,
    ));
}

#[cfg(target_os = "macos")]
fn finish_drag(drag: &MeetingDrag, panel: &WebviewWindow) {
    use objc2_app_kit::NSWindow;
    use objc2_foundation::NSPoint;
    use thingy_desktop_core::voice::avatar::Display;

    let (was_dragging, pending) = {
        let mut state = drag.lock();
        let was = state.press.take().is_some_and(|press| press.allowed);
        let pending = state.pending_height.take();
        (was, pending)
    };

    if was_dragging && let Ok(raw) = panel.ns_window() {
        // SAFETY: Tauri owns this live NSWindow on the main thread.
        let window = unsafe { &*raw.cast::<NSWindow>() };

        if let Some(screen) = window.screen() {
            let display = Display::read(&screen);
            let frame = window.frame();
            let min_x = display.visible.x;
            let max_x = (display.visible.x + display.visible.width - frame.size.width).max(min_x);
            let min_y = display.visible.y;
            let max_y = (display.safe_top() - frame.size.height).max(min_y);
            let x = frame.origin.x.clamp(min_x, max_x);
            let y = frame.origin.y.clamp(min_y, max_y);

            if (x - frame.origin.x).abs() > 0.5 || (y - frame.origin.y).abs() > 0.5 {
                window.setFrameOrigin(NSPoint::new(x, y));
            }
        }
    }

    if let Some(height) = pending
        && let Err(e) = place(panel, height, false)
    {
        log::warn!("sizing the meeting: {e}");
    }
}

/// Sizes the panel to `height`, starting in the screen's lower right corner
/// and keeping it inside the screen's work area wherever the user moves it.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn place(panel: &WebviewWindow, height: f64, initial: bool) -> tauri::Result<()> {
    let Some(screen) = panel.current_monitor()?.or(panel.primary_monitor()?) else {
        return Ok(());
    };
    let (scale, area) = (screen.scale_factor(), screen.work_area());
    let height = height.clamp(80.0, f64::from(area.size.height) / scale * SHARE);
    let width_px = WIDTH * scale;
    let height_px = height * scale;
    let area_x = f64::from(area.position.x);
    let area_y = f64::from(area.position.y);
    let area_w = f64::from(area.size.width);
    let area_h = f64::from(area.size.height);

    let (raw_x, raw_y) = if initial {
        let margin_px = MARGIN * scale;
        (
            area_x + area_w - width_px - margin_px,
            area_y + area_h - height_px - margin_px,
        )
    } else {
        let at = panel.outer_position()?;
        let size = panel.outer_size()?;
        let top = f64::from(at.y);
        let bottom = top + f64::from(size.height);
        let top_gap = top - area_y;
        let bottom_gap = (area_y + area_h) - bottom;
        let y = if bottom_gap <= top_gap {
            bottom - height_px
        } else {
            top
        };
        (f64::from(at.x), y)
    };

    let max_x = (area_x + area_w - width_px).max(area_x);
    let max_y = (area_y + area_h - height_px).max(area_y);
    let x = raw_x.clamp(area_x, max_x).round() as i32;
    let y = raw_y.clamp(area_y, max_y).round() as i32;
    panel.set_size(LogicalSize::new(WIDTH, height))?;
    panel.set_position(PhysicalPosition::new(x, y))
}

/// Shows the panel and starts a meeting, unless one goes on or waits.
#[tauri::command]
pub async fn meeting_start(
    app: AppHandle,
    meetings: State<'_, Arc<Meetings>>,
) -> Result<(), String> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = &app;
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    panel(&app)
        .and_then(|panel| panel.show())
        .map_err(|e| format!("The meeting panel did not open: {e}"))?;
    meetings.start();
    Ok(())
}

#[tauri::command]
pub fn meeting_state(meetings: State<'_, Arc<Meetings>>) -> MeetingView {
    meetings.view()
}

#[tauri::command]
pub fn meeting_stop(meetings: State<'_, Arc<Meetings>>) {
    meetings.stop();
}

/// Writes down what the user says too, or only the others.
#[tauri::command]
pub fn meeting_mic(meetings: State<'_, Arc<Meetings>>, on: bool) {
    meetings.set_hears(on);
}

#[tauri::command]
pub fn meeting_retry(meetings: State<'_, Arc<Meetings>>) {
    meetings.retry();
}

#[tauri::command]
pub fn meeting_discard(meetings: State<'_, Arc<Meetings>>) {
    meetings.discard();
}

/// Hides the panel of a meeting that is not going on; its recording waits.
#[tauri::command]
pub fn meeting_later(app: AppHandle) {
    AppShell(app).hide_panel();
}

/// Writes the notes, with the names the user gave the speakers.
#[tauri::command]
pub fn meeting_write(meetings: State<'_, Arc<Meetings>>, names: BTreeMap<u32, String>) {
    meetings.write(names);
}

/// Starts dragging the panel from a press on a non-interactive part of it.
#[tauri::command]
pub fn meeting_drag(app: AppHandle, window: WebviewWindow) {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = (app, window);

    #[cfg(all(
        not(target_os = "macos"),
        not(any(target_os = "android", target_os = "ios"))
    ))]
    {
        let _ = &app;

        if window.label() == LABEL
            && let Err(e) = window.start_dragging()
        {
            log::warn!("dragging the meeting: {e}");
        }
    }

    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSEvent, NSWindow};

        if window.label() != LABEL {
            return;
        }

        let drag = app.state::<Arc<MeetingDrag>>().inner().clone();
        let web = window.clone();
        let _ = window.run_on_main_thread(move || {
            if (NSEvent::pressedMouseButtons() & 1) == 0 {
                drag.lock().press = None;
                return;
            }

            let Ok(raw) = web.ns_window() else { return };
            // SAFETY: Tauri owns this live NSWindow on the main thread.
            let ns_window = unsafe { &*raw.cast::<NSWindow>() };
            let press = {
                let mut state = drag.lock();
                let press = state.press.get_or_insert_with(|| {
                    let mouse = NSEvent::mouseLocation();
                    let origin = ns_window.frame().origin;
                    Press {
                        mouse: (mouse.x, mouse.y),
                        origin: (origin.x, origin.y),
                        allowed: true,
                    }
                });
                press.allowed = true;
                *press
            };
            move_to(ns_window, press);
        });
    }
}

/// The panel's page needs `height`.
#[tauri::command]
pub fn meeting_fit(app: AppHandle, window: WebviewWindow, height: f64) {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = (app, window, height);
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        #[cfg(not(target_os = "macos"))]
        let _ = &app;

        if window.label() != LABEL {
            return;
        }

        #[cfg(target_os = "macos")]
        if app.state::<Arc<MeetingDrag>>().defer_fit(height) {
            return;
        }

        if let Err(e) = place(&window, height, false) {
            log::warn!("sizing the meeting: {e}");
        }
    }
}
