//! The command center window, hidden instead of closed. Entry points:
//! `open`, `hide_on_close`, `is_center`.

use crate::{
    bar,
    chat::dictation::Dictations,
    error::{CommandError, Result},
    thingy::{
        Thingy,
        state::{SavedWindow, WindowFrame},
    },
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Monitor, Runtime, State, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, Window, WindowEvent, async_runtime::JoinHandle,
};

pub const LABEL: &str = "center";
/// Prefix for additional command center windows (`center-1`, `center-2`, ...).
const EXTRA_PREFIX: &str = "center-";
/// Offset for cascading a newly opened window from the window that spawned it.
const CASCADE_OFFSET: f64 = 28.0;
/// Counter for unique secondary command center window labels.
static NEXT_WINDOW: AtomicU64 = AtomicU64::new(1);

/// Returns a fresh label for an additional command center window.
pub(crate) fn next_label() -> String {
    format!(
        "{EXTRA_PREFIX}{}",
        NEXT_WINDOW.fetch_add(1, Ordering::Relaxed)
    )
}
/// The window never shrinks below this.
const MIN_WIDTH: f64 = 720.0;
const MIN_HEIGHT: f64 = 520.0;
/// The size the window opens at, on a screen with room for it.
const OPEN_WIDTH: f64 = 1200.0;
const OPEN_HEIGHT: f64 = 800.0;
/// Most of the screen the window opens at, on a small one.
const SHARE: f64 = 0.9;
/// Told to a command center page when its window hides, minimizes, is
/// covered or goes to the background, and when it shows again, which pauses
/// and resumes what it draws.
const HIDDEN_EVENT: &str = "center-hidden";
const SHOWN_EVENT: &str = "center-shown";
/// How long the window rests after a move or resize before its frame is
/// saved.
const SAVE_PAUSE: Duration = Duration::from_millis(400);
/// How much of a saved frame must lie on one screen for the window to
/// open there again: enough to see and drag it.
const VISIBLE_WIDTH: f64 = 80.0;
const VISIBLE_HEIGHT: f64 = 40.0;

/// Where a window opens: `size` on the screen under the mouse, no more than
/// `share` of it, centered.
pub(crate) fn frame<R: Runtime>(
    app: &AppHandle<R>,
    share: f64,
    size: LogicalSize<f64>,
) -> Option<(LogicalPosition<f64>, LogicalSize<f64>)> {
    let cursor = app.cursor_position().ok()?;
    let monitor = app
        .monitor_from_point(cursor.x, cursor.y)
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let left = f64::from(area.position.x) / scale;
    let top = f64::from(area.position.y) / scale;
    let full_w = f64::from(area.size.width) / scale;
    let full_h = f64::from(area.size.height) / scale;
    let width = size.width.min(full_w * share);
    let height = size.height.min(full_h * share);
    let x = left + (full_w - width) / 2.0;
    let y = top + (full_h - height) / 2.0;
    Some((LogicalPosition::new(x, y), LogicalSize::new(width, height)))
}

fn bring_up<R: Runtime>(window: &WebviewWindow<R>) -> Result<(), CommandError> {
    if window.is_minimized()? {
        window.unminimize()?;
    }

    window.show()?;
    window.set_focus()?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub(crate) fn join_dock<R: Runtime>(app: &AppHandle<R>) {
    if let Err(e) = app.set_activation_policy(tauri::ActivationPolicy::Regular) {
        log::warn!("joining the Dock: {e}");
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn join_dock<R: Runtime>(_: &AppHandle<R>) {}

/// Builds a command center window with `label`. While any center window is
/// open Thingy sits in the Dock.
fn build_window<R: Runtime>(
    app: &AppHandle<R>,
    label: &str,
    saved: Option<WindowFrame>,
    cascade_from: Option<WindowFrame>,
    focus: bool,
) -> Result<WebviewWindow<R>, CommandError> {
    join_dock(app);
    let mut builder = crate::navigation::guard(WebviewWindowBuilder::new(
        app,
        label,
        WebviewUrl::App("center.html".into()),
    ))
    .title("Thingy")
    .resizable(true)
    // Files dragged in from Finder reach the page as HTML drops, as in the bar.
    .disable_drag_drop_handler()
    .maximizable(true)
    .min_inner_size(MIN_WIDTH, MIN_HEIGHT);
    #[cfg(target_os = "macos")]
    {
        builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
    }
    let available = screens(app);
    let placed = restore(saved, &available)
        .or_else(|| cascade_from.and_then(|parent| cascade(parent, &available)));
    builder = match placed {
        Some(placed) => builder
            .position(placed.x, placed.y)
            .inner_size(placed.width, placed.height),
        None => match frame(app, SHARE, opening_size(saved)) {
            Some((position, size)) => builder
                .position(position.x, position.y)
                .inner_size(size.width, size.height),
            None => builder.inner_size(OPEN_WIDTH, OPEN_HEIGHT).center(),
        },
    };
    let window = builder.build()?;

    if let Err(e) = watch_occlusion(&window) {
        log::warn!("watching whether {label} is covered: {e}");
    }

    if focus {
        window.set_focus()?;
    }

    Ok(window)
}

/// Builds the main command center window, restoring its last saved frame.
fn build<R: Runtime>(app: &AppHandle<R>) -> Result<(), CommandError> {
    let last = app
        .try_state::<Arc<Thingy>>()
        .and_then(|thingy| thingy.window_frame());
    build_window(app, LABEL, last, None, true)?;
    Ok(())
}

/// Places a new window offset from `parent` on the same screen, clamped inside
/// that screen's work area.
pub(crate) fn cascade(parent: WindowFrame, screens: &[Area]) -> Option<WindowFrame> {
    let cx = parent.x + parent.width / 2.0;
    let cy = parent.y + parent.height / 2.0;
    let area = screens
        .iter()
        .find(|a| cx >= a.left && cx <= a.left + a.width && cy >= a.top && cy <= a.top + a.height)
        .or_else(|| screens.first())?;
    let width = parent.width.clamp(MIN_WIDTH, area.width);
    let height = parent.height.clamp(MIN_HEIGHT, area.height);
    let max_x = (area.left + area.width - width).max(area.left);
    let max_y = (area.top + area.height - height).max(area.top);
    let mut x = parent.x + CASCADE_OFFSET;
    let mut y = parent.y + CASCADE_OFFSET;

    if x > max_x {
        x = area.left + CASCADE_OFFSET.min((max_x - area.left).max(0.0));
    }

    if y > max_y {
        y = area.top + CASCADE_OFFSET.min((max_y - area.top).max(0.0));
    }

    Some(WindowFrame {
        x: x.clamp(area.left, max_x),
        y: y.clamp(area.top, max_y),
        width,
        height,
    })
}

/// A screen's work area in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Area {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// The work area of every screen connected now.
fn screens<R: Runtime>(app: &AppHandle<R>) -> Vec<Area> {
    let monitors = app.available_monitors().unwrap_or_else(|e| {
        log::warn!("listing the screens: {e}");
        Vec::new()
    });
    monitors.iter().map(area_of).collect()
}

/// The work area of `monitor`.
fn area_of(monitor: &Monitor) -> Area {
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    Area {
        left: f64::from(area.position.x) / scale,
        top: f64::from(area.position.y) / scale,
        width: f64::from(area.size.width) / scale,
        height: f64::from(area.size.height) / scale,
    }
}

/// The saved frame to open the window at: `None` when there is none, or
/// it is smaller than the window may be, or not enough of it lies on any
/// of `screens` to see and drag it.
pub(crate) fn restore(saved: Option<WindowFrame>, screens: &[Area]) -> Option<WindowFrame> {
    let saved = saved?;
    let numbers = [saved.x, saved.y, saved.width, saved.height];

    if !numbers.iter().all(|n| n.is_finite()) {
        return None;
    }

    if saved.width < MIN_WIDTH || saved.height < MIN_HEIGHT {
        return None;
    }

    let on_screen = screens.iter().any(|area| {
        let across = (saved.x + saved.width).min(area.left + area.width) - saved.x.max(area.left);
        let down = (saved.y + saved.height).min(area.top + area.height) - saved.y.max(area.top);
        across >= VISIBLE_WIDTH && down >= VISIBLE_HEIGHT
    });
    on_screen.then_some(saved)
}

/// The size the window opens at where its saved place is gone, such as on a
/// screen no longer connected: the one it had, else the default.
pub(crate) fn opening_size(saved: Option<WindowFrame>) -> LogicalSize<f64> {
    saved
        .filter(|saved| saved.width.is_finite() && saved.height.is_finite())
        .filter(|saved| saved.width >= MIN_WIDTH && saved.height >= MIN_HEIGHT)
        .map_or(LogicalSize::new(OPEN_WIDTH, OPEN_HEIGHT), |saved| {
            LogicalSize::new(saved.width, saved.height)
        })
}

/// Whether `window` is maximized, a state its frame does not bring back.
/// macOS has no such state: it says so of any window that fills the screen,
/// also one the user sized or tiled there, and its frame is all there is.
fn maximized<R: Runtime>(window: &Window<R>) -> tauri::Result<bool> {
    Ok(!cfg!(target_os = "macos") && window.is_maximized()?)
}

/// Where `window` is now, unless it is hidden, minimized, maximized or
/// full screen, which the next launch should not open at.
fn current_frame<R: Runtime>(window: &Window<R>) -> Option<WindowFrame> {
    let normal = window.is_visible().ok()?
        && !window.is_minimized().ok()?
        && !maximized(window).ok()?
        && !window.is_fullscreen().ok()?;

    if !normal {
        return None;
    }

    let scale = window.scale_factor().ok()?;
    let position = window.outer_position().ok()?.to_logical::<f64>(scale);
    let size = window.inner_size().ok()?.to_logical::<f64>(scale);
    Some(WindowFrame {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    })
}

/// The window made wider while the side panel shows.
#[derive(Debug, Clone, Copy)]
struct Widening {
    before: WindowFrame,
    after: WindowFrame,
}

impl Widening {
    /// `frame` made `width` wide, moved left where it would leave the screen's
    /// `area`; `None` when that makes it no wider.
    fn of(frame: WindowFrame, width: f64, area: Area) -> Option<Self> {
        let width = width.min(area.width);

        if width <= frame.width {
            return None;
        }

        let x = frame.x.min(area.left + area.width - width);
        Some(Self {
            before: frame,
            after: WindowFrame { x, width, ..frame },
        })
    }

    /// `now` with its earlier width, and its earlier place unless the user
    /// moved it. A window the user resized stays as it is.
    fn undone(&self, now: WindowFrame) -> WindowFrame {
        let near = |a: f64, b: f64| (a - b).abs() < 2.0;

        if !near(now.width, self.after.width) {
            return now;
        }

        let x = if near(now.x, self.after.x) {
            self.before.x
        } else {
            now.x
        };
        WindowFrame {
            x,
            width: self.before.width,
            ..now
        }
    }
}

/// How long the window takes to grow or shrink for the side panel.
const ROOM_TIME: Duration = Duration::from_millis(220);

/// The room made for the side panel, per command center window.
#[derive(Default)]
pub(crate) struct Widened(Mutex<HashMap<String, Room>>);

#[derive(Default)]
struct Room {
    /// How the window was widened, while it is.
    widening: Option<Widening>,
    /// Where the window is on its way to, and when it is there.
    moving: Option<(WindowFrame, Instant)>,
}

impl Widened {
    fn rooms(&self) -> MutexGuard<'_, HashMap<String, Room>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn clear(&self, label: &str) {
        self.rooms().remove(label);
    }
}

impl Room {
    /// Where `window` is, or will be once it stops moving.
    fn frame<R: Runtime>(&self, window: &Window<R>) -> Option<WindowFrame> {
        let now = current_frame(window)?;
        Some(match self.moving {
            Some((to, until)) if Instant::now() < until => to,
            _ => now,
        })
    }
}

/// Moves and sizes `window` to `frame`, which has its height and top.
#[cfg(target_os = "macos")]
fn place(window: &Window, frame: WindowFrame, animate: bool) -> Result<(), CommandError> {
    use objc2::{msg_send, rc::Retained};
    use objc2_app_kit::{NSAnimationContext, NSWindow};

    if !animate {
        return Ok(jump(window, frame)?);
    }

    let ns_window = window.ns_window()?;
    // SAFETY: Tauri hands out the window's live NSWindow, and commands that
    // are not async run on the main thread.
    let ns_window = unsafe { &*ns_window.cast::<NSWindow>() };
    let mut to = ns_window.frame();
    to.origin.x = frame.x;
    to.size.width = frame.width;

    NSAnimationContext::beginGrouping();
    NSAnimationContext::currentContext().setDuration(ROOM_TIME.as_secs_f64());
    // SAFETY: `animator` returns a proxy that takes the window's own messages.
    unsafe {
        let animator: Retained<NSWindow> = msg_send![ns_window, animator];
        animator.setFrame_display(to, true);
    }
    NSAnimationContext::endGrouping();
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn place(window: &Window, frame: WindowFrame, _: bool) -> Result<(), CommandError> {
    Ok(jump(window, frame)?)
}

/// Moves and sizes `window` to `frame` at once.
fn jump(window: &Window, frame: WindowFrame) -> tauri::Result<()> {
    window.set_size(LogicalSize::new(frame.width, frame.height))?;
    window.set_position(LogicalPosition::new(frame.x, frame.y))
}

/// Makes the window `width` of the page's pixels wide, so the side panel fits
/// beside the chat, as far as the screen has room. Returns the width it gets,
/// `None` when it stays as it is.
#[tauri::command]
pub fn center_make_room(
    window: Window,
    widened: State<'_, Widened>,
    thingy: State<'_, Arc<Thingy>>,
    width: f64,
    animate: bool,
) -> Result<Option<f64>, CommandError> {
    let zoom = thingy.zoom().factor();
    let Some(monitor) = window.current_monitor()? else {
        return Ok(None);
    };
    let made = {
        let mut rooms = widened.rooms();
        let room = rooms.entry(window.label().to_owned()).or_default();
        let Some(frame) = room.frame(&window) else {
            return Ok(None);
        };

        // Such as after a reload: it still has the room made earlier.
        if room
            .widening
            .is_some_and(|earlier| earlier.undone(frame) != frame)
        {
            return Ok(None);
        }

        room.widening = Widening::of(frame, width * zoom, area_of(&monitor));
        let Some(made) = room.widening else {
            return Ok(None);
        };
        room.moving = Some((made.after, Instant::now() + ROOM_TIME));
        made
    };

    place(&window, made.after, animate)?;
    Ok(Some(made.after.width / zoom))
}

/// Gives the window the width it had before `center_make_room`, and returns
/// it; `None` when it stays as it is.
#[tauri::command]
pub fn center_give_back_room(
    window: Window,
    widened: State<'_, Widened>,
    thingy: State<'_, Arc<Thingy>>,
    animate: bool,
) -> Result<Option<f64>, CommandError> {
    let before = {
        let mut rooms = widened.rooms();
        let Some(room) = rooms.get_mut(window.label()) else {
            return Ok(None);
        };
        let Some(widening) = room.widening.take() else {
            return Ok(None);
        };
        let Some(frame) = room.frame(&window) else {
            return Ok(None);
        };
        let before = widening.undone(frame);

        if before == frame {
            return Ok(None);
        }

        room.moving = Some((before, Instant::now() + ROOM_TIME));
        before
    };

    place(&window, before, animate)?;
    Ok(Some(before.width / thingy.zoom().factor()))
}

/// Where `window` is, without the temporary room made for the side panel.
fn base_frame<R: Runtime>(window: &Window<R>) -> Option<WindowFrame> {
    let mut frame = current_frame(window)?;

    if let Some(widened) = window.app_handle().try_state::<Widened>()
        && let Some(widening) = widened.rooms().get(window.label()).and_then(|r| r.widening)
    {
        frame = widening.undone(frame);
    }

    Some(frame)
}

/// Saves every visible command center window's frame and current view for the
/// next launch. Leaves the saved list alone when no center window is visible,
/// so quitting from the menu bar keeps the last workspace.
pub(crate) fn save_workspace<R: Runtime>(app: &AppHandle<R>) {
    let Some(thingy) = app.try_state::<Arc<Thingy>>() else {
        return;
    };
    let targets = app.try_state::<super::CurrentTargets>();
    let mut entries: Vec<(String, SavedWindow)> = app
        .webview_windows()
        .into_iter()
        .filter(|(label, _)| is_center(label))
        .filter_map(|(label, webview)| {
            let frame = base_frame(&webview.as_ref().window())?;
            let target = targets.as_ref().and_then(|t| t.get(&label));
            Some((label, SavedWindow { frame, target }))
        })
        .collect();

    if entries.is_empty() {
        return;
    }

    // Main window first, then additional windows in creation order.
    entries.sort_by(|(a, _), (b, _)| match (a == LABEL, b == LABEL) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.cmp(b),
    });

    if let Some((_, main)) = entries.iter().find(|(label, _)| label == LABEL) {
        thingy.set_window_frame(main.frame);
    }

    thingy.set_saved_windows(entries.into_iter().map(|(_, saved)| saved).collect());
}

/// Saves the open command center windows now, as Thingy quits.
pub(crate) fn save_main_frame<R: Runtime>(app: &AppHandle<R>) {
    save_workspace(app);
}

/// The save waiting for windows to rest after a move, resize or navigation.
#[derive(Default)]
pub(crate) struct FrameSave(Mutex<Option<JoinHandle<()>>>);

/// Saves the workspace once windows have rested for `SAVE_PAUSE`.
pub(crate) fn save_workspace_later<R: Runtime>(app: &AppHandle<R>) {
    let Some(save) = app.try_state::<FrameSave>() else {
        return;
    };
    let app = app.clone();
    let task = tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SAVE_PAUSE).await;
        save_workspace(&app);
    });
    let earlier = save
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .replace(task);

    if let Some(earlier) = earlier {
        earlier.abort();
    }
}

/// Opens a new secondary command center window with `label`, cascaded from
/// `from` when it is a command center window.
pub(crate) fn open_new<R: Runtime>(
    app: &AppHandle<R>,
    label: &str,
    from: Option<&Window<R>>,
) -> Result<(), CommandError> {
    bar::hide(app);
    let cascade_from = from.filter(|w| is_center(w.label())).and_then(base_frame);
    build_window(app, label, None, cascade_from, true)?;
    Ok(())
}

/// Opens every command center window saved from the previous run, restoring
/// its frame and view. Falls back to opening the main window when none were saved.
pub fn restore_workspace<R: Runtime>(app: &AppHandle<R>) -> Result<(), CommandError> {
    let saved = app
        .try_state::<Arc<Thingy>>()
        .map(|thingy| thingy.saved_windows())
        .unwrap_or_default();

    if saved.is_empty() {
        return open(app);
    }

    bar::hide(app);
    let pending = app.try_state::<super::Pending>();
    let targets = app.try_state::<super::CurrentTargets>();
    let mut main_window = None;

    for (index, entry) in saved.into_iter().enumerate() {
        let label = if index == 0 {
            LABEL.to_owned()
        } else {
            next_label()
        };

        if let Some(target) = entry.target.filter(|t| t.is_restorable()) {
            if let Some(pending) = pending.as_ref() {
                pending.put(&label, target.clone());
            }

            if let Some(targets) = targets.as_ref() {
                targets.set(&label, Some(target));
            }
        }

        let window = build_window(app, &label, Some(entry.frame), None, false)?;

        if index == 0 {
            main_window = Some(window);
        }
    }

    if let Some(window) = main_window {
        window.set_focus()?;
    }

    Ok(())
}

/// Shows the window, opening it if needed. A window that was closed is
/// only hidden, so it comes back with what it showed.
pub fn open<R: Runtime>(app: &AppHandle<R>) -> Result<(), CommandError> {
    bar::hide(app);
    let Some(window) = app.get_webview_window(LABEL) else {
        return build(app);
    };

    if !window.is_visible()? {
        join_dock(app);
        bring_up(&window)?;
        // WKWebView may still report a hidden window as visible, so the
        // page hears it from here.
        tell(app, LABEL, true, Tell::Always);
        save_workspace_later(app);
        return Ok(());
    }

    bring_up(&window)
}

/// Closing the main window hides it instead, so it keeps its page, data
/// and scroll and reopens at once; its data keeps syncing slowly while
/// hidden. False for any other window, which closes as before.
pub(crate) fn hide_on_close<R: Runtime>(window: &Window<R>) -> bool {
    if window.label() != LABEL {
        return false;
    }

    let app = window.app_handle();
    let others_open = center_open(app, LABEL);
    app.state::<Arc<Dictations>>().stop_in(LABEL);

    // When this is the last visible window, save its frame and view before
    // hiding so quitting from the menu bar still restores it next launch.
    if !others_open {
        save_workspace(app);
    }

    if let Err(e) = window.hide() {
        log::warn!("hiding the window: {e}");
        return false;
    }

    if others_open {
        save_workspace(app);
    }

    // Its chat stays in `Shown`: only the focused window holds notices back,
    // and it comes back on the same chat.
    tell(app, LABEL, false, Tell::Always);
    closed(app, LABEL);
    true
}

/// Cmd-W: closes the window it came from, which for the main window hides
/// it (`hide_on_close`).
#[tauri::command]
pub fn center_close_window(window: Window) -> Result<(), CommandError> {
    Ok(window.close()?)
}

#[tauri::command]
pub fn open_center(app: AppHandle) -> Result<(), CommandError> {
    open(&app)
}

/// Whether any command center window is on screen, leaving out `closing`,
/// which may still be listed. The main window hides when closed.
fn center_open<R: Runtime>(app: &AppHandle<R>, closing: &str) -> bool {
    app.webview_windows().iter().any(|(label, window)| {
        label != closing && is_center(label) && window.is_visible().unwrap_or(true)
    })
}

/// The command center is an ordinary window: while it is open Thingy sits in
/// the Dock and Cmd-Tab, and goes back to the menu bar once it closes.
#[cfg(target_os = "macos")]
pub(crate) fn closed<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if is_center(label)
        && !center_open(app, label)
        && let Err(e) = app.set_activation_policy(tauri::ActivationPolicy::Accessory)
    {
        log::warn!("leaving the Dock: {e}");
    }
}

/// Whether `label` is a command center window (the main one or an extra one).
pub(crate) fn is_center(label: &str) -> bool {
    label == LABEL || label.starts_with(EXTRA_PREFIX)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn closed<R: Runtime>(_: &AppHandle<R>, _: &str) {}

/// Whether the command center page was last told its window shows; no entry
/// before it was told anything.
#[derive(Default)]
pub(crate) struct OnScreen(Mutex<HashMap<String, bool>>);

impl OnScreen {
    fn told(&self) -> MutexGuard<'_, HashMap<String, bool>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records that `label` shows or not, true if that changed.
    fn record(&self, label: &str, shown: bool) -> bool {
        self.told().insert(label.to_owned(), shown) != Some(shown)
    }

    /// The window closed for good.
    pub(crate) fn clear(&self, label: &str) {
        self.told().remove(label);
    }
}

/// Whether a page hears its window's state again when nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tell {
    /// A single event the page may have missed, or a page that was
    /// reloaded since it last heard.
    Always,
    /// One of a burst, such as a resize while dragging.
    Changed,
}

/// Tells page `label` whether its window is on screen.
fn tell<R: Runtime>(app: &AppHandle<R>, label: &str, shown: bool, when: Tell) {
    let changed = app
        .try_state::<OnScreen>()
        .is_none_or(|told| told.record(label, shown));

    if !changed && when == Tell::Changed {
        return;
    }

    #[cfg(windows)]
    webview_shows(app, label, shown);

    let event = if shown { SHOWN_EVENT } else { HIDDEN_EVENT };

    if let Err(e) = app.emit_to(label, event, ()) {
        log::warn!("telling {label} whether it shows: {e}");
    }
}

/// Tells WebView2 whether window `label` shows. It throttles the page's
/// timers and frees memory only while told it is hidden; a minimized or
/// hidden window does not tell it.
#[cfg(windows)]
fn webview_shows<R: Runtime>(app: &AppHandle<R>, label: &str, shown: bool) {
    let Some(window) = app.get_webview_window(label) else {
        return;
    };
    let told = window.with_webview(move |webview| {
        // SAFETY: Tauri hands out the webview's live controller and runs
        // this on the main thread, where WebView2 expects its calls.
        if let Err(e) = unsafe { webview.controller().SetIsVisible(shown) } {
            log::warn!("telling WebView2 whether its window shows: {e}");
        }
    });

    if let Err(e) = told {
        log::warn!("reaching the webview of {label}: {e}");
    }
}

/// What a window event says about whether a command center window shows:
/// `None` when it says nothing. `on_screen` asks the window system.
fn shown_after(event: &WindowEvent, on_screen: impl FnOnce() -> bool) -> Option<(bool, Tell)> {
    match event {
        // Minimizing and restoring resize the window on Linux and Windows;
        // macOS says so through occlusion (`watch_occlusion`).
        WindowEvent::Focused(true) => Some((true, Tell::Always)),
        WindowEvent::Focused(false) | WindowEvent::Resized(_) | WindowEvent::Moved(_) => {
            Some((on_screen(), Tell::Changed))
        }
        _ => None,
    }
}

/// Follows a command center window's events, so its page pauses while it
/// is minimized, covered or in the background.
pub(crate) fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if !is_center(window.label()) {
        return;
    }

    if matches!(event, WindowEvent::Resized(_) | WindowEvent::Moved(_)) {
        save_workspace_later(window.app_handle());
    }

    if matches!(event, WindowEvent::Focused(true))
        && let Some(shown) = window.app_handle().try_state::<super::Shown>()
        && let Some(session) = shown.get(window.label())
    {
        crate::notices::notify::dismiss_session(window.app_handle(), &session);
    }

    if let Some((shown, when)) = shown_after(event, || on_screen(window)) {
        tell(window.app_handle(), window.label(), shown, when);
    }
}

/// Whether `window` is on screen: shown and not minimized.
#[cfg(not(target_os = "macos"))]
fn on_screen<R: Runtime>(window: &Window<R>) -> bool {
    window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false)
}

/// Whether any part of `window` is on screen: not hidden, minimized, fully
/// covered or on another Space. Main thread only.
#[cfg(target_os = "macos")]
fn on_screen<R: Runtime>(window: &Window<R>) -> bool {
    use objc2_app_kit::{NSWindow, NSWindowOcclusionState};

    let Ok(ns_window) = window.ns_window() else {
        return true;
    };
    // SAFETY: Tauri hands out the window's live NSWindow, and this runs on
    // the main thread, from a window event or an AppKit notification.
    let ns_window = unsafe { &*ns_window.cast::<NSWindow>() };
    ns_window
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible)
}

/// What `NSNotificationCenter` returns to remove an observer with.
#[cfg(target_os = "macos")]
type Observer =
    objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>;

#[cfg(target_os = "macos")]
thread_local! {
    /// The occlusion observer of each command center window. Main thread only.
    static OCCLUSION: std::cell::RefCell<HashMap<String, Observer>> =
        std::cell::RefCell::new(HashMap::new());
}

/// Tells the page when its window is minimized, covered, on another Space
/// or back, which macOS reports only as occlusion. Main thread only.
#[cfg(target_os = "macos")]
fn watch_occlusion<R: Runtime>(window: &WebviewWindow<R>) -> Result<(), CommandError> {
    use block2::RcBlock;
    use objc2_app_kit::{NSWindow, NSWindowDidChangeOcclusionStateNotification};
    use objc2_foundation::{NSNotification, NSNotificationCenter};
    use std::ptr::NonNull;

    let ns_window = window.ns_window()?;
    let watched = window.as_ref().window();
    let label = watched.label().to_owned();
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        tell(
            watched.app_handle(),
            watched.label(),
            on_screen(&watched),
            Tell::Changed,
        );
    });
    // SAFETY: the object is the window's live NSWindow. With no queue the
    // block runs where AppKit posts the notification, on the main thread,
    // and `forget` removes it before the window goes.
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSWindowDidChangeOcclusionStateNotification),
            Some(&*ns_window.cast::<NSWindow>()),
            None,
            &block,
        )
    };
    OCCLUSION.with_borrow_mut(|observers| observers.insert(label, observer));
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn watch_occlusion<R: Runtime>(_: &WebviewWindow<R>) -> Result<(), CommandError> {
    Ok(())
}

/// Window `label` is gone: forgets what its page was told and stops
/// watching it.
pub(crate) fn forget<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if let Some(told) = app.try_state::<OnScreen>() {
        told.clear(label);
    }

    if let Some(widened) = app.try_state::<Widened>() {
        widened.clear(label);
    }

    if let Some(pending) = app.try_state::<super::Pending>() {
        pending.clear(label);
    }

    if let Some(targets) = app.try_state::<super::CurrentTargets>() {
        targets.clear(label);
    }

    if is_center(label) {
        save_workspace_later(app);
    }

    #[cfg(target_os = "macos")]
    if let Some(observer) = OCCLUSION.with_borrow_mut(|observers| observers.remove(label)) {
        let observer: &objc2::runtime::AnyObject = (*observer).as_ref();
        // SAFETY: the observer came from `addObserverForName` on this center.
        unsafe { objc2_foundation::NSNotificationCenter::defaultCenter().removeObserver(observer) };
    }
}
