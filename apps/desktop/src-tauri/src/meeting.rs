//! Meeting notes in the Tauri app: the core's
//! (`thingy_desktop_core::meeting`), with a small window over the call.

use crate::center;
use std::{collections::BTreeMap, sync::Arc};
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
    place(&panel, HEIGHT)?;
    Ok(panel)
}

/// Makes the panel `height` tall, its lower right corner where it was, or
/// the screen's the first time.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn place(panel: &WebviewWindow, height: f64) -> tauri::Result<()> {
    let Some(screen) = panel.current_monitor()?.or(panel.primary_monitor()?) else {
        return Ok(());
    };
    let (scale, area) = (screen.scale_factor(), screen.work_area());
    let height = height.clamp(80.0, f64::from(area.size.height) / scale * SHARE);
    let size = panel.outer_size()?;
    let corner = if panel.is_visible()? {
        let at = panel.outer_position()?;
        (
            f64::from(at.x) + f64::from(size.width),
            f64::from(at.y) + f64::from(size.height),
        )
    } else {
        (
            f64::from(area.position.x) + f64::from(area.size.width) - MARGIN * scale,
            f64::from(area.position.y) + f64::from(area.size.height) - MARGIN * scale,
        )
    };
    panel.set_size(LogicalSize::new(WIDTH, height))?;
    panel.set_position(PhysicalPosition::new(
        (corner.0 - WIDTH * scale).round() as i32,
        (corner.1 - height * scale).round() as i32,
    ))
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

/// The panel's page needs `height`.
#[tauri::command]
pub fn meeting_fit(window: WebviewWindow, height: f64) {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = (window, height);
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if window.label() == LABEL
        && let Err(e) = place(&window, height)
    {
        log::warn!("sizing the meeting: {e}");
    }
}
