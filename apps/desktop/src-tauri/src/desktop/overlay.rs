//! The overlay while the assistant works: two windows over the main
//! display that never take focus. The ring window covers the display and
//! lets every click through; it draws a glow where the assistant last
//! clicked or scrolled. The strip window is small, at the top centre under
//! the menu bar and the notch, and takes clicks: it says what the assistant
//! is working on and has Stop. A window that lets clicks through gets no pointer events
//! at all, so Stop needs a window of its own.

use super::hands::{self, Spot};
use serde::Serialize;
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, Runtime, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};
use thingy_desktop_core::desktop::{Overlay, Place, SessionId, TITLE};
use thingy_desktop_core::voice::avatar::Area;
use thingy_proto::desktop::{Held, Permission};

pub(crate) const RING: &str = "desktop-ring";
pub(crate) const STRIP: &str = "desktop-strip";
/// What the overlay's pages follow (`Work`).
const WORK_EVENT: &str = "desktop-work";
/// The permissions a session found missing, for the main window.
pub(crate) const ACCESS_EVENT: &str = "desktop-access";
const STRIP_WIDTH: f64 = 520.0;
const STRIP_HEIGHT: f64 = 64.0;
/// Space between the menu bar and the strip.
const STRIP_GAP: f64 = 6.0;
/// Who watches Escape twice while the assistant works.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const ESCAPE_OWNER: &str = "overlay";

/// What the overlay's pages draw, as an event.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Work {
    Begin {
        goal: String,
    },
    /// Where the assistant last clicked or scrolled, in the ring window's
    /// CSS pixels.
    Point {
        x: f64,
        y: f64,
    },
    /// The user took over: the assistant waits until they say to go on.
    /// A `Begin` follows when it goes on.
    Paused,
    /// Where the work is: in front, or in the background in `app`.
    Place {
        place: Shown,
    },
    End,
}

/// Where the work is, as the pages read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Shown {
    pub background: bool,
    pub app: Option<String>,
}

impl From<Place> for Shown {
    fn from(place: Place) -> Self {
        match place {
            Place::Front => Self {
                background: false,
                app: None,
            },
            Place::Background { app } => Self {
                background: true,
                app,
            },
        }
    }
}

/// The overlay on this computer's screen.
pub(crate) struct ScreenOverlay<R: Runtime> {
    app: AppHandle<R>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The sessions shown, oldest first; the newest one's goal is shown.
    sessions: Vec<(SessionId, String)>,
    /// Permissions a session needed and did not have.
    needed: Vec<Permission>,
    /// Where the work is now.
    place: Option<Place>,
}

impl<R: Runtime> ScreenOverlay<R> {
    pub(crate) fn new(app: AppHandle<R>) -> Self {
        Self {
            app,
            state: Mutex::new(State::default()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The goal shown now, if the assistant is at work.
    pub(crate) fn goal(&self) -> Option<String> {
        self.state().sessions.last().map(|(_, goal)| goal.clone())
    }

    /// The permissions a session needed that are still not granted.
    pub(crate) fn needed(&self) -> Vec<Permission> {
        let missing = hands::missing(hands::permissions());
        let mut state = self.state();
        state.needed.retain(|p| missing.contains(p));
        state.needed.clone()
    }

    /// Tells the overlay's pages, and the avatar, whose chip says what the
    /// assistant is doing.
    fn emit(&self, work: &Work) {
        // The avatar has no use for where the assistant clicks.
        let avatar = (!matches!(work, Work::Point { .. })).then_some(crate::voice::avatar::LABEL);

        for label in [RING, STRIP].into_iter().chain(avatar) {
            if let Err(e) = self.app.emit_to(label, WORK_EVENT, work) {
                log::debug!("telling the overlay: {e}");
            }
        }
    }

    fn show(&self) {
        let Some((ring, strip)) = self.windows() else {
            return;
        };

        // Docked as live mode's pill, the avatar says what Thingy does: the
        // strip would sit behind it as a second overlay.
        let docked = crate::voice::avatar::is_docked(&self.app);

        if let Err(e) = place(&self.app, &ring, &strip)
            .and_then(|()| ring.show())
            .and_then(|()| if docked { Ok(()) } else { strip.show() })
        {
            log::warn!("showing the overlay: {e}");
        }

        #[cfg(target_os = "macos")]
        {
            let app = self.app.clone();
            let shown = ring.clone();
            let watched = self.app.run_on_main_thread(move || {
                // A window gets its number once it is on screen.
                note_click_through(&shown);
                let stopper = app.clone();
                super::escape::watch(ESCAPE_OWNER, move || {
                    if let Some(desktop) = stopper.try_state::<std::sync::Arc<super::Desktop>>() {
                        desktop.stop();
                    }
                });
                // The user taking over the mouse or keyboard pauses the work.
                super::takeover::watch(move || {
                    if let Some(desktop) = app.try_state::<std::sync::Arc<super::Desktop>>() {
                        desktop.pause();
                    }
                });
            });

            if let Err(e) = watched {
                log::debug!("watching Escape: {e}");
            }
        }
    }

    fn hide(&self) {
        self.emit(&Work::End);

        if let Some((ring, strip)) = self.windows() {
            for window in [ring, strip] {
                if let Err(e) = window.hide() {
                    log::debug!("hiding the overlay: {e}");
                }
            }
        }

        #[cfg(target_os = "macos")]
        if let Err(e) = self.app.run_on_main_thread(|| {
            super::escape::unwatch(ESCAPE_OWNER);
            super::takeover::unwatch();
        }) {
            log::debug!("unwatching Escape: {e}");
        }
    }

    fn windows(&self) -> Option<(WebviewWindow<R>, WebviewWindow<R>)> {
        Some((
            self.app.get_webview_window(RING)?,
            self.app.get_webview_window(STRIP)?,
        ))
    }

    /// `at` in the ring window's CSS pixels: the main display's points,
    /// from the window's corner.
    fn on_ring(&self, at: Spot) -> Work {
        let corner = self
            .app
            .primary_monitor()
            .ok()
            .flatten()
            .map(|monitor| monitor.position().to_logical::<f64>(monitor.scale_factor()));
        let (x, y) = corner.map_or((0.0, 0.0), |corner| (corner.x, corner.y));
        Work::Point {
            x: at.x - x,
            y: at.y - y,
        }
    }
}

impl<R: Runtime> Overlay for ScreenOverlay<R> {
    fn begin(&self, id: SessionId, goal: &str) {
        let first = {
            let mut state = self.state();
            state.sessions.retain(|(shown, _)| *shown != id);
            state.sessions.push((id, goal.to_owned()));
            state.sessions.len() == 1
        };
        self.emit(&Work::Begin {
            goal: goal.to_owned(),
        });

        if first {
            self.show();
        }
    }

    fn point(&self, at: Spot) {
        self.emit(&self.on_ring(at));
    }

    fn end(&self, id: SessionId) {
        let (was, left) = {
            let mut state = self.state();
            let was = state.sessions.len();
            state.sessions.retain(|(shown, _)| *shown != id);
            (was, state.sessions.last().map(|(_, goal)| goal.clone()))
        };

        match left {
            Some(goal) => self.emit(&Work::Begin { goal }),
            None if was > 0 => {
                self.state().place = None;
                self.hide();
            }
            None => {}
        }
    }

    fn missing(&self, permission: Permission) {
        let needed = {
            let mut state = self.state();

            if state.needed.contains(&permission) {
                return;
            }

            state.needed.push(permission);
            state.needed.clone()
        };

        if let Err(e) = self.app.emit(ACCESS_EVENT, needed) {
            log::debug!("asking for {}: {e}", permission.as_ref());
        }
    }

    fn stopped(&self) {
        let was = {
            let mut state = self.state();
            state.place = None;
            std::mem::take(&mut state.sessions)
        };

        if !was.is_empty() {
            self.hide();
        }
    }

    fn working(&self, place: Place) {
        self.state().place = Some(place.clone());
        self.emit(&Work::Place {
            place: place.into(),
        });
    }

    fn held(&self, held: Option<Held>) {
        match held {
            Some(Held::Paused) => self.emit(&Work::Paused),
            // Going on shows the work again.
            Some(Held::Other) | None => {
                if let Some(goal) = self.goal() {
                    self.emit(&Work::Begin { goal });
                }

                let place = self.state().place.clone();

                if let Some(place) = place {
                    self.emit(&Work::Place {
                        place: place.into(),
                    });
                }
            }
        }
    }
}

/// Makes the overlay's two windows, hidden. Call on the main thread.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn make_windows<R: Runtime, M: Manager<R>>(manager: &M) -> tauri::Result<()> {
    let window = |label: &str, part: &str| {
        crate::navigation::guard(WebviewWindowBuilder::new(
            manager,
            label,
            WebviewUrl::App(format!("overlay.html?part={part}").into()),
        ))
        .title(TITLE)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible_on_all_workspaces(true)
        .focused(false)
        .visible(false)
    };
    let ring = window(RING, "ring").build()?;
    ring.set_focusable(false)?;
    ring.set_ignore_cursor_events(true)?;
    note_click_through(&ring);
    let strip = window(STRIP, "strip")
        .inner_size(STRIP_WIDTH, STRIP_HEIGHT)
        // One click on Stop works without making Thingy active first.
        .accept_first_mouse(true)
        .build()?;
    strip.set_focusable(false)?;
    Ok(())
}

/// Notes the ring window's number, so a click under it is not taken for
/// one on Thingy. Call on the main thread.
#[cfg(target_os = "macos")]
fn note_click_through<R: Runtime>(ring: &WebviewWindow<R>) {
    let Ok(ns_window) = ring.ns_window() else {
        return;
    };
    // SAFETY: Tauri hands out the window's live NSWindow, and this runs on
    // the main thread, where AppKit wants it read.
    let ns_window = unsafe { &*ns_window.cast::<objc2_app_kit::NSWindow>() };
    hands::lets_clicks_through(i64::try_from(ns_window.windowNumber()).unwrap_or(0));
}

#[cfg(not(target_os = "macos"))]
fn note_click_through<R: Runtime>(_: &WebviewWindow<R>) {}

/// Places the overlay again on the screens there are now, if it is up.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn screens_changed<R: Runtime>(app: &AppHandle<R>) {
    let (Some(ring), Some(strip)) = (app.get_webview_window(RING), app.get_webview_window(STRIP))
    else {
        return;
    };

    if !ring.is_visible().unwrap_or(false) {
        return;
    }

    if let Err(e) = place(app, &ring, &strip) {
        log::warn!("placing the overlay on the screens now: {e}");
    }
}

/// The ring window over the whole main display, the strip at the top
/// centre of what the menu bar and the notch leave.
fn place<R: Runtime>(
    app: &AppHandle<R>,
    ring: &WebviewWindow<R>,
    strip: &WebviewWindow<R>,
) -> tauri::Result<()> {
    let Some(monitor) = app.primary_monitor()? else {
        return Ok(());
    };
    ring.set_position(*monitor.position())?;
    ring.set_size(*monitor.size())?;

    let scale = monitor.scale_factor();
    strip.set_size(LogicalSize::new(STRIP_WIDTH, STRIP_HEIGHT))?;
    strip.set_position(strip_at(main_area(&monitor), scale))
}

/// The strip's top left corner, centred at the top of `area`, the main
/// display's free area in physical pixels, on a screen of `scale`.
fn strip_at(area: Area, scale: f64) -> PhysicalPosition<i32> {
    let x = area.x + (area.width - STRIP_WIDTH * scale) / 2.0;
    let y = area.y + STRIP_GAP * scale;
    PhysicalPosition::new(x.round() as i32, y.round() as i32)
}

/// The main display's free area. On the Mac it keeps clear of the notch,
/// which the work area reaches with the menu bar hidden; AppKit lists the
/// main display first.
fn main_area(monitor: &tauri::Monitor) -> Area {
    #[cfg(target_os = "macos")]
    if let Some(screen) = thingy_desktop_core::voice::avatar::motion::safe_screens()
        .and_then(|screens| screens.into_iter().next())
    {
        return screen.area;
    }

    let work = monitor.work_area();
    Area {
        x: f64::from(work.position.x),
        y: f64::from(work.position.y),
        width: f64::from(work.size.width),
        height: f64::from(work.size.height),
    }
}

#[cfg(test)]
#[path = "../tests/desktop_overlay.rs"]
mod tests;
