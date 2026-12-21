//! The avatar: Thingy on screen while the rest of it is out of sight. A
//! small window that stays on top and never takes focus, with the robot of
//! the app icon in it. It shows live mode, its approvals while the bar is
//! hidden, new notices, and what the assistant does on the Mac. "Show the
//! assistant on screen" keeps it up the rest of the time; off, it only comes
//! for those. The user drags it anywhere, which is remembered, or tucks it
//! into the screen's edge as a small tab.
//!
//! The window is only as big as what it shows, so the desktop around it
//! takes clicks. The robot sits in one corner of the window, the one facing
//! the middle of the screen, and the chip and cards grow away from it.
//!
//! In live mode it docks, however live mode started and whether or not the
//! bar is up: it glides to the very top centre of the screen and becomes a
//! black capsule around the notch, as if the notch grew, with the robot on
//! its left and the voice's level on its right. Thingy's reply shows on a
//! card under it. The page hears the notch's size (`NOTCH_EVENT`) to fit
//! around it; a screen with none gets a capsule hanging from its top edge.
//! When live mode ends it glides back to its spot, which docking never
//! changes.
//!
//! While the quick bar is up the robot sits just left of it, level with its
//! field, as if the two were one, and glides back to its spot when the bar
//! goes. A click on the robot opens the bar and a double click starts live
//! mode: the bar opens on the first click at once, and the robot only joins
//! it once a second click can no longer come, so that click still finds it.
//!
//! On macOS, motion tracks the pointer and coasts on the main run loop.
//! Without native tracking, a drag let go with speed throws it: the drag stays native, so it follows
//! the pointer smoothly, and its moves are kept. When the mouse button comes
//! up the page gets the last of them and flies the robot on, slowing down,
//! crossing shared edges and sticking to outer edges until it settles
//! (`throw-state.ts`), moving the window every frame with `throw_to`.

use super::event::LiveEvent;
use crate::{
    center,
    desktop::{STRIP, ScreenOverlay},
    thingy::{
        Thingy,
        state::{AvatarPoint, AvatarSpot},
    },
};
use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Runtime, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, Window,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
pub use thingy_desktop_core::voice::avatar::{
    Area, Avatar, CELL, Clicked, Clicks, Corner, DockScreen, MARGIN, Notch, Press, Release, Screen,
    beside_bar, corner_at, default_spot, dock_frame, dock_left, double_click_interval, frame,
    glide_step, is_click, reduce_motion, screen_at, spot_of,
};
#[cfg(target_os = "macos")]
use thingy_desktop_core::voice::avatar::{Display, motion};

pub const LABEL: &str = "avatar";
/// How far, in physical pixels, a move may land from where Thingy put the
/// window and still be Thingy's own.
const SLOP: f64 = 2.0;
/// How long after the last move of a drag the spot is written down.
const SAVE_AFTER: Duration = Duration::from_millis(500);
/// What the page hears when the robot's corner changes after a drag.
const CORNER_EVENT: &str = "avatar-corner";
/// What the page hears when Hide tucks it away or it comes back.
const TUCKED_EVENT: &str = "avatar-tucked";
/// What the page hears when the bar opens or hides.
const BAR_EVENT: &str = "avatar-bar";
/// What the page hears when it docks at the top of the screen or leaves it.
const DOCKED_EVENT: &str = "avatar-docked";
/// What the page hears of the notch of the screen it docks on, or null.
const NOTCH_EVENT: &str = "avatar-notch";
/// How long a glide to the top of the screen and back takes, in frames of
/// `FRAME`.
const GLIDE_FRAMES: u32 = 14;
const FRAME: Duration = Duration::from_millis(16);
/// What the page hears when a drag is let go, with its last moves.
const THROWN_EVENT: &str = "avatar-thrown";
/// How far back a drag's moves are kept for the speed it is let go with.
const KEPT_MOVES: Duration = Duration::from_millis(200);
/// What every window hears when the setting changes.
pub(crate) const SHOWN_EVENT: &str = "avatar-shown";

const TALK: &str = "avatar-talk";
const HIDE: &str = "avatar-hide";
const OPEN: &str = "avatar-open";

/// A move of a drag: where the robot was, `ms` before it was let go.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
struct Sample {
    ms: f64,
    x: f64,
    y: f64,
}

/// What the page gets when a drag is let go, to throw the robot: the drag's
/// last moves, the screens, and the robot's square and its gap to the
/// screen's edge in logical pixels.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Thrown {
    samples: Vec<Sample>,
    screens: Vec<Screen>,
    cell: f64,
    margin: f64,
}

/// The drag's moves in the last `KEPT_MOVES` before `now`, as samples.
fn samples(moves: &VecDeque<(Instant, AvatarPoint)>, now: Instant) -> Vec<Sample> {
    moves
        .iter()
        .filter(|(when, _)| now.duration_since(*when) <= KEPT_MOVES)
        .map(|(when, at)| Sample {
            ms: -now.duration_since(*when).as_secs_f64() * 1000.0,
            x: at.x,
            y: at.y,
        })
        .collect()
}

/// What the page needs when it loads.
#[derive(Debug, Clone, Serialize)]
pub struct AvatarState {
    pub native: bool,
    pub tucked: bool,
    /// The bar is up, and shows the approval and notice cards itself.
    pub bar: bool,
    /// Docked at the top of the screen as live mode's capsule.
    pub docked: bool,
    /// The notch of the screen it is docked on.
    pub notch: Option<Notch>,
    pub corner: Corner,
    /// What the assistant is doing on the Mac, if it is at work.
    pub goal: Option<String>,
    /// Live mode's view now: a page that loads after live mode started
    /// missed it.
    live: Option<LiveEvent>,
}

/// The page's state at load.
pub fn state<R: Runtime>(
    app: &AppHandle<R>,
    goal: Option<String>,
    live: Option<LiveEvent>,
) -> AvatarState {
    AvatarState {
        native: app.try_state::<Avatar>().is_some_and(|a| a.place().native),
        tucked: spot(app).tucked,
        bar: crate::bar::is_open(app),
        docked: is_docked(app),
        notch: app.try_state::<Avatar>().and_then(|a| a.place().notch),
        corner: app
            .try_state::<Avatar>()
            .map(|a| a.place().corner)
            .unwrap_or_default(),
        goal,
        live,
    }
}

/// Shows the avatar at launch when the setting asks for it.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    if wanted(app)
        && let Err(e) = show(app)
    {
        log::warn!("showing the avatar: {e}");
    }
}

/// Shows the avatar, making its window the first time.
pub fn show<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let avatar = match app.get_webview_window(LABEL) {
        Some(avatar) => avatar,
        None => build(app)?,
    };
    avatar.set_focusable(false)?;
    let size = avatar.inner_size()?.cast();
    let tab = app.try_state::<Avatar>().is_some_and(|a| a.place().tab);
    put(app, &avatar, size, tab)?;
    avatar.show()
}

/// The avatar goes back to how it rests: up when the setting shows it,
/// otherwise hidden.
pub fn rest<R: Runtime>(app: &AppHandle<R>) {
    if wanted(app) {
        return;
    }

    if let Some(state) = app.try_state::<Avatar>() {
        state.place().glide = None;
    }

    if let Some(avatar) = app.get_webview_window(LABEL)
        && let Err(e) = avatar.hide()
    {
        log::warn!("hiding the avatar: {e}");
    }
}

/// Live mode went on: the avatar glides to the top
/// centre of the screen under the mouse and becomes live mode's capsule.
pub fn dock<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let avatar = match app.get_webview_window(LABEL) {
        Some(avatar) => avatar,
        None => build(app)?,
    };
    let Some(area) = screen_under_mouse(app)? else {
        return show(app);
    };
    let Some(state) = app.try_state::<Avatar>() else {
        return show(app);
    };
    let shown = avatar.is_visible().unwrap_or(false);
    let was = {
        let mut place = state.place();
        // It goes straight to the top: no glide from its spot.
        place.glide = None;
        place.docked.replace(area)
    };
    // The pill says what Thingy does on the Mac: the strip at the top of the
    // screen would sit behind it as a second overlay.
    strip_shown(app, false);

    if was.is_none() {
        tell_docked(app, true);
    }

    if !shown {
        return show(app);
    }

    let size = avatar.inner_size()?.cast();
    put(app, &avatar, size, false)
}

/// Live mode ended: the avatar glides back to its
/// spot as the robot.
pub fn undock<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<Avatar>() else {
        return;
    };

    if state.place().docked.take().is_none() {
        return;
    }

    tell_docked(app, false);
    let working = app
        .try_state::<Arc<ScreenOverlay<R>>>()
        .is_some_and(|overlay| overlay.goal().is_some());
    strip_shown(app, working);
    let Some(avatar) = app.get_webview_window(LABEL) else {
        return;
    };
    let back = avatar.inner_size().and_then(|size| {
        let tab = state.place().tab;
        target(app, size.cast(), tab)
    });

    match back {
        Ok(Some(to)) if avatar.is_visible().unwrap_or(false) => {
            if let Err(e) = glide(app, &avatar, to) {
                log::warn!("taking the avatar back to its spot: {e}");
            }
        }
        Ok(_) => {}
        Err(e) => log::warn!("taking the avatar back to its spot: {e}"),
    }
}

/// Whether the avatar is docked as live mode's pill.
pub(crate) fn is_docked<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<Avatar>()
        .is_some_and(|a| a.place().docked.is_some())
}

/// Puts the avatar back on the screens there are now, after a display came
/// or went or changed resolution: docked around the notch of the screen
/// that has one, or at its spot.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn screens_changed<R: Runtime>(app: &AppHandle<R>) {
    let Some(avatar) = app.get_webview_window(LABEL) else {
        return;
    };

    if !avatar.is_visible().unwrap_or(false) {
        return;
    }

    let tab = app.try_state::<Avatar>().is_some_and(|a| a.place().tab);
    let placed = avatar
        .inner_size()
        .and_then(|size| put(app, &avatar, size.cast(), tab));

    if let Err(e) = placed {
        log::warn!("placing the avatar on the screens now: {e}");
    }
}

/// Places the windows Thingy keeps near the top of a screen again whenever
/// the screens change, so none is left under a notch or on a screen gone.
/// Call once, on the main thread.
#[cfg(target_os = "macos")]
pub(crate) fn watch_screens<R: Runtime>(app: &AppHandle<R>) {
    use block2::RcBlock;
    use objc2_app_kit::NSApplicationDidChangeScreenParametersNotification;
    use objc2_foundation::{NSNotification, NSNotificationCenter};
    use std::ptr::NonNull;

    let app = app.clone();
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        screens_changed(&app);
        crate::desktop::screens_changed(&app);
    });
    // SAFETY: with no object and no queue the block runs on the main thread,
    // where AppKit posts the notification. It watches for the app's life.
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidChangeScreenParametersNotification),
            None,
            None,
            &block,
        )
    };
    std::mem::forget(observer);
}

/// Shows or hides the strip that says what the assistant does on the Mac.
fn strip_shown<R: Runtime>(app: &AppHandle<R>, shown: bool) {
    let Some(strip) = app.get_webview_window(STRIP) else {
        return;
    };
    let done = if shown { strip.show() } else { strip.hide() };

    if let Err(e) = done {
        log::debug!("showing or hiding the strip by the avatar: {e}");
    }
}

fn tell_docked<R: Runtime>(app: &AppHandle<R>, docked: bool) {
    if app.get_webview_window(LABEL).is_some()
        && let Err(e) = app.emit_to(LABEL, DOCKED_EVENT, docked)
    {
        log::debug!("telling the avatar it docked: {e}");
    }
}

/// Moves the window to `to` over a few frames, or at once when the user
/// asked for less motion. A `put` while it goes changes where it lands.
fn glide<R: Runtime>(
    app: &AppHandle<R>,
    avatar: &WebviewWindow<R>,
    to: PhysicalPosition<i32>,
) -> tauri::Result<()> {
    let Some(state) = app.try_state::<Avatar>() else {
        return avatar.set_position(to);
    };
    let from = avatar.outer_position()?;

    if from == to || reduce_motion() {
        let mut place = state.place();
        place.glide = None;
        place.placed = Some(to);
        drop(place);
        return avatar.set_position(to);
    }

    let number = {
        let mut place = state.place();
        place.glides += 1;
        place.glide = Some((place.glides, to));
        place.glides
    };
    let app = app.clone();
    let avatar = avatar.clone();
    tauri::async_runtime::spawn(async move {
        for frame in 1..=GLIDE_FRAMES {
            tokio::time::sleep(FRAME).await;
            let Some(state) = app.try_state::<Avatar>() else {
                return;
            };
            let at = {
                let mut place = state.place();
                let Some((_, to)) = place.glide.filter(|(n, _)| *n == number) else {
                    return;
                };
                let t = f64::from(frame) / f64::from(GLIDE_FRAMES);
                let at = glide_step(from.cast(), to.cast(), t).cast::<i32>();
                place.placed = Some(at);

                if frame == GLIDE_FRAMES {
                    place.glide = None;
                }

                at
            };

            if let Err(e) = avatar.set_position(at) {
                log::debug!("gliding the avatar: {e}");
                return;
            }
        }
    });
    Ok(())
}

/// Sizes the window to `width` by `height` of its page, in logical
/// pixels, keeping the robot where it is; `tab` when it is tucked into the
/// edge. Returns the corner the page puts the robot in.
pub fn fit<R: Runtime>(
    app: &AppHandle<R>,
    width: f64,
    height: f64,
    tab: bool,
) -> tauri::Result<Corner> {
    let Some(avatar) = app.get_webview_window(LABEL) else {
        return Ok(Corner::default());
    };
    let scale = avatar.scale_factor()?;
    let size = PhysicalSize::new(
        (width.max(1.0) * scale).round(),
        (height.max(1.0) * scale).round(),
    );
    let now = avatar.inner_size()?;

    // Docked, the size and the place change together, so the capsule's
    // centre never leaves the notch.
    if is_docked(app) {
        put(app, &avatar, size, tab)?;
    } else if size.width >= f64::from(now.width) && size.height >= f64::from(now.height) {
        // Resizing keeps the top left corner, so the window moves first when
        // it shrinks: what is past the robot for a moment is never seen.
        avatar.set_size(size.cast::<u32>())?;
        put(app, &avatar, size, tab)?;
    } else {
        put(app, &avatar, size, tab)?;
        avatar.set_size(size.cast::<u32>())?;
    }

    Ok(app
        .try_state::<Avatar>()
        .map(|a| a.place().corner)
        .unwrap_or_default())
}

/// The window moved. A move Thingy did not make is the user dragging the
/// robot: its new spot is kept, and written down once the drag stops.
pub fn moved<R: Runtime>(window: &Window<R>, at: PhysicalPosition<i32>) {
    let app = window.app_handle();
    let Some(avatar) = app.try_state::<Avatar>() else {
        return;
    };
    // AppKit reports our own moves asynchronously, sometimes several frames late.
    if avatar.place().native {
        return;
    }

    let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor()) else {
        return;
    };
    let (moves, turned, spot, watch) = {
        let mut place = avatar.place();
        let own = place.placed.is_some_and(|p| {
            f64::from((p.x - at.x).abs()) <= SLOP && f64::from((p.y - at.y).abs()) <= SLOP
        });

        // Docked, beside the bar or gliding, every move is Thingy's.
        if own || place.held() {
            return;
        }

        // Thrown, only a move with the button down is the user's: a new drag.
        if place.thrown {
            if mouse_down() != Some(true) {
                return;
            }

            place.thrown = false;
        }

        place.moves += 1;
        let spot = spot_of(at.cast(), size.cast(), scale, place.corner);
        place.spot = Some(spot);
        let now = Instant::now();
        place
            .drag
            .retain(|(when, _)| now.duration_since(*when) <= KEPT_MOVES);
        place.drag.push_back((now, spot));
        let watch = !place.watching && mouse_down() == Some(true);
        place.watching |= watch;
        let turned = area_at(app, spot)
            .map(|area| corner_at(spot, area))
            .filter(|corner| *corner != place.corner);

        // Past the middle of the screen the robot takes the window's other
        // corner, and the page lays out the other way round.
        if let Some(corner) = turned {
            place.corner = corner;
        }

        (place.moves, turned, spot, watch)
    };

    if watch {
        watch_release(app);
    }

    if let Some(corner) = turned
        && let Err(e) = app.emit_to(LABEL, CORNER_EVENT, corner)
    {
        log::debug!("telling the avatar its corner: {e}");
    }

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SAVE_AFTER).await;
        let Some(avatar) = app.try_state::<Avatar>() else {
            return;
        };

        if avatar.place().moves != moves {
            return;
        }

        keep_spot(&app, spot);
    });
}

/// Waits for the mouse button that drags the robot to come up, then hands
/// the page the drag's last moves to throw it with. With less motion asked
/// for it stays where it was let go.
fn watch_release<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        while mouse_down() == Some(true) {
            tokio::time::sleep(FRAME).await;
        }

        let Some(avatar) = app.try_state::<Avatar>() else {
            return;
        };
        let moves = {
            let mut place = avatar.place();
            place.watching = false;
            let moves = std::mem::take(&mut place.drag);

            if place.held() {
                return;
            }

            moves
        };

        if reduce_motion() {
            return;
        }

        let screens = match screens(&app) {
            Ok(screens) => screens,
            Err(e) => {
                log::debug!("reading the screens for a throw: {e}");
                return;
            }
        };

        let thrown = Thrown {
            samples: samples(&moves, Instant::now()),
            screens,
            cell: CELL,
            margin: MARGIN,
        };

        if let Err(e) = app.emit_to(LABEL, THROWN_EVENT, thrown) {
            log::debug!("throwing the avatar: {e}");
        }
    });
}

/// Whether the left mouse button is down, or None where it cannot be told,
/// so nothing is thrown there.
#[cfg(target_os = "macos")]
fn mouse_down() -> Option<bool> {
    Some(objc2_app_kit::NSEvent::pressedMouseButtons() & 1 == 1)
}

#[cfg(not(target_os = "macos"))]
fn mouse_down() -> Option<bool> {
    None
}

/// Moves the thrown robot's centre to `at`, and with `last` writes it down
/// as its spot. False once it cannot be thrown any more: docked, tucked,
/// gliding or gone, so the page stops.
pub fn throw_to<R: Runtime>(
    app: &AppHandle<R>,
    at: AvatarPoint,
    last: bool,
) -> tauri::Result<bool> {
    let (Some(avatar), Some(state)) = (app.get_webview_window(LABEL), app.try_state::<Avatar>())
    else {
        return Ok(false);
    };
    let Some(screen) = screen_at(at, screens(app)?) else {
        // Between screens for a frame: the next one lands on one.
        return Ok(true);
    };
    let size = avatar.inner_size()?.cast();
    let (to, turned) = {
        let mut place = state.place();

        if place.held() {
            place.thrown = false;
            let spot = place.spot;
            drop(place);
            // Docked or tucked mid-flight: where it got to is its spot.
            if let Some(at) = spot {
                keep_spot(app, at);
            }
            return Ok(false);
        }

        let to = frame(at, size, screen.scale, screen.area, false).cast();
        let corner = corner_at(at, screen.area);
        let turned = (corner != place.corner).then_some(corner);
        place.placed = Some(to);
        place.spot = Some(at);
        place.corner = corner;
        // The drag's own save would put it back where it was let go.
        place.moves += 1;
        place.thrown = !last;
        place.thrown_at = Some(Instant::now());
        (to, turned)
    };
    avatar.set_position(to)?;

    if let Some(corner) = turned
        && let Err(e) = app.emit_to(LABEL, CORNER_EVENT, corner)
    {
        log::debug!("telling the avatar its corner: {e}");
    }

    if last {
        keep_spot(app, at);
    }

    Ok(true)
}

/// The robot was pressed: a click may follow. Returns whether it would be
/// the second click of a double click, which starts live mode.
pub fn pressed<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<bool> {
    let (Some(avatar), Some(state)) = (app.get_webview_window(LABEL), app.try_state::<Avatar>())
    else {
        return Ok(false);
    };
    let window = avatar.outer_position()?;
    let bar = crate::bar::is_open(app);
    let at = Instant::now();
    let mut place = state.place();
    place.press = Some(Press {
        at,
        window,
        moves: place.moves,
    });
    place.bar_at_press = bar;
    Ok(place.clicks.at(at, double_click_interval()) == Clicks::Double)
}

/// The press on the robot was let go: the click it made, or None for a
/// drag, a throw or a catch.
pub fn released<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Option<Clicked>> {
    let (Some(avatar), Some(state)) = (app.get_webview_window(LABEL), app.try_state::<Avatar>())
    else {
        return Ok(None);
    };
    let window = avatar.outer_position()?;
    let scale = avatar.scale_factor()?;
    let mut place = state.place();
    let Some(press) = place.press.take() else {
        return Ok(None);
    };
    let release = Release {
        at: Instant::now(),
        window,
        moves: place.moves,
        thrown: place.thrown_at,
    };

    if place.suppress_click || !is_click(press, release, scale) {
        place.clicks.break_off();
        return Ok(None);
    }

    let clicks = place
        .clicks
        .click(press.at, release.at, double_click_interval());
    Ok(Some(Clicked {
        clicks,
        bar: place.bar_at_press,
    }))
}

/// Writes `at` down as the robot's spot.
fn keep_spot<R: Runtime>(app: &AppHandle<R>, at: AvatarPoint) {
    if let Some(thingy) = app.try_state::<Arc<Thingy>>() {
        let tucked = thingy.avatar_spot().tucked;
        thingy.set_avatar_spot(AvatarSpot {
            at: Some(at),
            tucked,
        });
    }
}

/// Hide tucks the avatar into the screen's edge as a tab; a click on the
/// tab brings it back.
pub fn tuck<R: Runtime>(app: &AppHandle<R>, tucked: bool) {
    if let Some(thingy) = app.try_state::<Arc<Thingy>>() {
        let spot = thingy.avatar_spot();
        thingy.set_avatar_spot(AvatarSpot { tucked, ..spot });
    }

    if let Err(e) = app.emit_to(LABEL, TUCKED_EVENT, tucked) {
        log::debug!("telling the avatar it is tucked: {e}");
    }
}

/// Tells the page whether the bar is up: while it is, the bar shows the
/// approval and notice cards; live mode stays in the avatar's pill.
fn tell_bar<R: Runtime>(app: &AppHandle<R>, open: bool) {
    if app.get_webview_window(LABEL).is_some()
        && let Err(e) = app.emit_to(LABEL, BAR_EVENT, open)
    {
        log::debug!("telling the avatar about the bar: {e}");
    }
}

/// Counts a showing or hiding of the bar; returns its number and whether a
/// single click on the robot was let go just now, so a second one may come.
fn bar_turn<R: Runtime>(app: &AppHandle<R>) -> Option<(u64, bool)> {
    let state = app.try_state::<Avatar>()?;
    let mut place = state.place();
    place.bar_turns += 1;
    let clicked = place.clicks.at(Instant::now(), double_click_interval()) == Clicks::Double;
    Some((place.bar_turns, clicked))
}

/// The bar opened with its window's top left corner at `at`, in physical
/// pixels, when known. The robot joins it `after` that long.
pub fn bar_opened<R: Runtime>(
    app: &AppHandle<R>,
    at: Option<PhysicalPosition<i32>>,
    after: Duration,
) {
    tell_bar(app, true);
    let Some((turn, _)) = bar_turn(app) else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if !after.is_zero() {
            tokio::time::sleep(after).await;
        }

        if let Err(e) = join_bar(&app, turn, at) {
            log::warn!("putting the avatar beside the bar: {e}");
        }
    });
}

/// The bar hid: a robot beside it glides back to its spot. When a click on
/// the robot closed it, it waits until a second click can no longer come,
/// so that click still finds it.
pub fn bar_hidden<R: Runtime>(app: &AppHandle<R>) {
    tell_bar(app, false);
    let Some((turn, clicked)) = bar_turn(app) else {
        return;
    };

    if !clicked {
        if let Err(e) = leave_bar(app, turn) {
            log::warn!("taking the avatar back from the bar: {e}");
        }
        return;
    }

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(double_click_interval()).await;

        if let Err(e) = leave_bar(&app, turn) {
            log::warn!("taking the avatar back from the bar: {e}");
        }
    });
}

/// Glides the robot beside the bar at `at`, or where the bar's window is,
/// unless the bar went or changed since `turn`, or the robot is away:
/// hidden, tucked, docked or in flight.
fn join_bar<R: Runtime>(
    app: &AppHandle<R>,
    turn: u64,
    at: Option<PhysicalPosition<i32>>,
) -> tauri::Result<()> {
    let (Some(avatar), Some(bar), Some(state)) = (
        app.get_webview_window(LABEL),
        app.get_webview_window(crate::bar::LABEL),
        app.try_state::<Avatar>(),
    ) else {
        return Ok(());
    };

    if !avatar.is_visible()? || !bar.is_visible()? {
        return Ok(());
    }

    let corner = match at {
        Some(at) => at,
        None => bar.outer_position()?,
    };
    let from = AvatarPoint {
        x: f64::from(corner.x),
        y: f64::from(corner.y),
    };
    let Some(screen) = screen_at(from, screens(app)?) else {
        return Ok(());
    };
    let at = beside_bar(corner.cast(), screen.scale);
    // On a narrow screen the robot keeps to its edge, over the bar's.
    let half = CELL / 2.0 * screen.scale;
    let at = AvatarPoint {
        x: at.x.max(screen.area.x + half),
        y: at.y,
    };
    let before = {
        let mut place = state.place();

        if place.bar_turns != turn || place.tab || place.docked.is_some() || place.thrown {
            return Ok(());
        }

        place.beside = Some(at);
        place.corner
    };
    let size = avatar.inner_size()?.cast();

    if let Some(to) = target(app, size, false)? {
        glide(app, &avatar, to)?;
    }

    tell_turned(app, before);
    Ok(())
}

/// A robot beside the bar glides back to its spot, unless the bar showed
/// again since it hid at `turn`.
fn leave_bar<R: Runtime>(app: &AppHandle<R>, turn: u64) -> tauri::Result<()> {
    let (Some(avatar), Some(state)) = (app.get_webview_window(LABEL), app.try_state::<Avatar>())
    else {
        return Ok(());
    };
    let (was, before, tab) = {
        let mut place = state.place();

        if place.bar_turns != turn {
            return Ok(());
        }

        (place.beside.take(), place.corner, place.tab)
    };

    // Docked, live mode's pill stays where it is.
    if was.is_none() || is_docked(app) || !avatar.is_visible()? {
        return Ok(());
    }

    let size = avatar.inner_size()?.cast();

    if let Some(to) = target(app, size, tab)? {
        glide(app, &avatar, to)?;
    }

    tell_turned(app, before);
    Ok(())
}

/// Tells the page the robot's corner when it is no longer `before`.
fn tell_turned<R: Runtime>(app: &AppHandle<R>, before: Corner) {
    let Some(corner) = app.try_state::<Avatar>().map(|a| a.place().corner) else {
        return;
    };

    if corner != before
        && let Err(e) = app.emit_to(LABEL, CORNER_EVENT, corner)
    {
        log::debug!("telling the avatar its corner: {e}");
    }
}

/// Show the assistant on screen was turned on or off. Off, the avatar
/// stays while it is needed: live mode or a notice card is in it.
pub fn set_shown<R: Runtime>(app: &AppHandle<R>, shown: bool, needed: bool) {
    if let Some(thingy) = app.try_state::<Arc<Thingy>>() {
        thingy.set_show_avatar(shown);
    }

    if shown {
        if let Err(e) = show(app) {
            log::warn!("showing the avatar: {e}");
        }
    } else if !needed {
        rest(app);
    }

    if let Err(e) = app.emit(SHOWN_EVENT, shown) {
        log::debug!("telling the windows about the avatar: {e}");
    }
}

/// The menu a right click on the robot opens: Talk (when live mode is on),
/// Hide and Open Thingy.
pub fn menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let Some(avatar) = app.get_webview_window(LABEL) else {
        return Ok(());
    };
    let tucked = spot(app).tucked;
    let menu = Menu::new(app)?;

    if super::LIVE_ENABLED {
        menu.append(&MenuItem::with_id(app, TALK, "Talk", true, None::<&str>)?)?;
    }

    menu.append(&MenuItem::with_id(
        app,
        HIDE,
        if tucked { "Show" } else { "Hide" },
        true,
        None::<&str>,
    )?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(
        app,
        OPEN,
        "Open Thingy",
        true,
        None::<&str>,
    )?)?;
    avatar.popup_menu(&menu)
}

fn on_menu<R: Runtime>(window: &Window<R>, event: MenuEvent) {
    let app = window.app_handle();

    match event.id().as_ref() {
        TALK => {
            // Talk asks for what a double click does: live mode.
            if let Some(voice) = app.try_state::<Arc<super::Voice>>() {
                voice.talk(Clicked {
                    clicks: Clicks::Double,
                    bar: false,
                });
            }
        }
        HIDE => tuck(app, !spot(app).tucked),
        OPEN => {
            if let Err(e) = center::open(app) {
                log::warn!("opening Thingy from the avatar: {e}");
            }
        }
        _ => {}
    }
}

fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<WebviewWindow<R>> {
    let avatar = crate::navigation::guard(WebviewWindowBuilder::new(
        app,
        LABEL,
        WebviewUrl::App("avatar.html".into()),
    ))
    .title("Thingy")
    .inner_size(CELL, CELL)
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
    .on_menu_event(on_menu)
    .build()?;
    #[cfg(target_os = "macos")]
    install_motion(&avatar)?;
    over_full_screen(&avatar);
    Ok(avatar)
}

/// Lets AppKit drag and throw the avatar, keeping its spot and turning
/// its page through `app`.
#[cfg(target_os = "macos")]
fn install_motion<R: Runtime>(avatar: &WebviewWindow<R>) -> tauri::Result<()> {
    struct Host<R: Runtime>(AppHandle<R>);

    impl<R: Runtime> motion::Host for Host<R> {
        fn avatar(&self) -> &Avatar {
            self.0.state::<Avatar>().inner()
        }

        fn keep_spot(&self, at: AvatarPoint) {
            keep_spot(&self.0, at);
        }

        fn turned(&self, corner: Corner) {
            if let Err(error) = self.0.emit_to(LABEL, CORNER_EVENT, corner) {
                log::debug!("turning the avatar: {error}");
            }
        }
    }

    let web = avatar.clone();
    avatar.run_on_main_thread(move || {
        let Ok(raw) = web.ns_window() else { return };
        // SAFETY: Tauri owns this live window on the main thread.
        let window = unsafe { &*raw.cast::<objc2_app_kit::NSWindow>() };
        motion::install(window, Arc::new(Host(web.app_handle().clone())));
    })
}

/// Lets the avatar show on every Space and over
/// full-screen apps, above ordinary floating windows.
#[cfg(target_os = "macos")]
pub(super) fn over_full_screen<R: Runtime>(avatar: &WebviewWindow<R>) {
    use objc2_app_kit::{NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior};

    let window = avatar.clone();
    let done = avatar.run_on_main_thread(move || {
        let Ok(ns_window) = window.ns_window() else {
            return;
        };
        // SAFETY: Tauri hands out the window's live NSWindow, and this runs
        // on the main thread, where AppKit wants it changed.
        let ns_window = unsafe { &*ns_window.cast::<NSWindow>() };
        ns_window.setCollectionBehavior(
            ns_window.collectionBehavior()
                | NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        ns_window.setLevel(NSStatusWindowLevel);
    });

    if let Err(e) = done {
        log::debug!("letting the avatar over full-screen apps: {e}");
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn over_full_screen<R: Runtime>(_: &WebviewWindow<R>) {}

/// Puts the window, `size` big, with the robot at its spot: the one the user
/// left it at, or the bottom right corner of the main screen.
fn put<R: Runtime>(
    app: &AppHandle<R>,
    avatar: &WebviewWindow<R>,
    size: PhysicalSize<f64>,
    tab: bool,
) -> tauri::Result<()> {
    if let Some(area) = app.try_state::<Avatar>().and_then(|a| a.place().docked) {
        return put_docked(app, avatar, size, area);
    }

    let Some(to) = target(app, size, tab)? else {
        return Ok(());
    };

    if let Some(state) = app.try_state::<Avatar>() {
        let mut place = state.place();

        // A glide under way lands there instead.
        if let Some((number, _)) = place.glide {
            place.glide = Some((number, to));
            return Ok(());
        }

        place.placed = Some(to);
    }

    avatar.set_position(to)
}

/// Where the window goes, `size` big: docked at the top of its screen, or
/// with the robot at its spot. Docking leaves the spot alone.
fn target<R: Runtime>(
    app: &AppHandle<R>,
    size: PhysicalSize<f64>,
    tab: bool,
) -> tauri::Result<Option<PhysicalPosition<i32>>> {
    let docked = app.try_state::<Avatar>().and_then(|a| a.place().docked);

    if let Some(area) = docked {
        return Ok(Some(dock_frame(size, area).cast()));
    }

    let beside = app.try_state::<Avatar>().and_then(|a| a.place().beside);

    // Beside the bar the spot stays as it was, to go back to.
    if !tab
        && let Some(at) = beside
        && let Some(screen) = screen_at(at, screens(app)?)
    {
        if let Some(state) = app.try_state::<Avatar>() {
            let mut place = state.place();
            place.tab = false;
            place.corner = corner_at(at, screen.area);
        }

        return Ok(Some(
            frame(at, size, screen.scale, screen.area, false).cast(),
        ));
    }

    let Some((at, area, scale)) = spot_on_screen(app)? else {
        return Ok(None);
    };

    if let Some(state) = app.try_state::<Avatar>() {
        let mut place = state.place();
        place.spot = Some(at);
        place.tab = tab;
        place.corner = corner_at(at, area);
    }

    Ok(Some(frame(at, size, scale, area, tab).cast()))
}

/// The whole of the screen under the mouse, menu bar and all, or of the
/// main screen.
fn screen_under_mouse<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Option<Area>> {
    let cursor = app.cursor_position()?;
    let full = |monitor: &tauri::Monitor| Area {
        x: f64::from(monitor.position().x),
        y: f64::from(monitor.position().y),
        width: f64::from(monitor.size().width),
        height: f64::from(monitor.size().height),
    };
    let at = AvatarPoint {
        x: cursor.x,
        y: cursor.y,
    };

    if let Some(monitor) = app
        .available_monitors()?
        .iter()
        .find(|monitor| full(monitor).contains(at))
    {
        return Ok(Some(full(monitor)));
    }

    Ok(app.primary_monitor()?.map(|monitor| full(&monitor)))
}

/// Sizes the docked window to `size` and puts it at the top of the screen
/// with the notch, or the main screen, centred on it. On the Mac AppKit
/// places it, in points, in one frame change: the size Tauri sets lands on
/// the main queue later, so a place worked out from the window's frame
/// would be for the size before, off the notch by half the change.
#[cfg(target_os = "macos")]
fn put_docked<R: Runtime>(
    app: &AppHandle<R>,
    avatar: &WebviewWindow<R>,
    size: PhysicalSize<f64>,
    _: Area,
) -> tauri::Result<()> {
    let scale = avatar.scale_factor()?;
    let (width, height) = (size.width / scale, size.height / scale);
    let window = avatar.clone();
    let app = app.clone();
    avatar.run_on_main_thread(move || {
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSWindow;
        use objc2_foundation::{NSPoint, NSRect, NSSize};

        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(screen) = dock_screen(mtm) else {
            return;
        };
        let Ok(ns_window) = window.ns_window() else {
            return;
        };
        // SAFETY: Tauri hands out the window's live NSWindow, and this runs
        // on the main thread, where AppKit wants it changed.
        let ns_window = unsafe { &*ns_window.cast::<NSWindow>() };
        let frame = NSRect::new(
            NSPoint::new(dock_left(screen, width), screen.top - height),
            NSSize::new(width, height),
        );
        ns_window.setFrame_display(frame, true);
        tell_notch(&app, screen.notch.map(|(_, notch)| notch));
    })
}

#[cfg(not(target_os = "macos"))]
fn put_docked<R: Runtime>(
    app: &AppHandle<R>,
    avatar: &WebviewWindow<R>,
    size: PhysicalSize<f64>,
    area: Area,
) -> tauri::Result<()> {
    tell_notch(app, None);
    let screen = DockScreen {
        x: area.x,
        width: area.width,
        top: area.y,
        notch: None,
    };
    avatar.set_size(size.cast::<u32>())?;
    avatar.set_position(PhysicalPosition::new(dock_left(screen, size.width), area.y).cast::<i32>())
}

/// The screen live mode docks on: the one with the notch, else the main
/// screen, the one in use.
#[cfg(target_os = "macos")]
fn dock_screen(mtm: objc2::MainThreadMarker) -> Option<DockScreen> {
    use objc2_app_kit::NSScreen;

    let of = |screen: &NSScreen| Display::read(screen).dock();
    let screens: Vec<DockScreen> = NSScreen::screens(mtm).iter().map(|s| of(&s)).collect();
    screens
        .iter()
        .copied()
        .find(|screen| screen.notch.is_some())
        .or_else(|| NSScreen::mainScreen(mtm).map(|s| of(&s)))
        .or_else(|| screens.first().copied())
}

/// Tells the page the notch it sits around, when it changed.
fn tell_notch<R: Runtime>(app: &AppHandle<R>, notch: Option<Notch>) {
    let Some(state) = app.try_state::<Avatar>() else {
        return;
    };

    if std::mem::replace(&mut state.place().notch, notch) == notch {
        return;
    }

    if let Err(e) = app.emit_to(LABEL, NOTCH_EVENT, notch) {
        log::debug!("telling the avatar the notch: {e}");
    }
}

/// The robot's spot, the work area of the screen it is on and that screen's
/// scale. A spot on a screen no longer there starts over in the corner.
fn spot_on_screen<R: Runtime>(
    app: &AppHandle<R>,
) -> tauri::Result<Option<(AvatarPoint, Area, f64)>> {
    let now = app.try_state::<Avatar>().and_then(|a| a.place().spot);

    if let Some(at) = now.or(spot(app).at)
        && let Some(screen) = screen_at(at, screens(app)?)
    {
        return Ok(Some((at, screen.area, screen.scale)));
    }

    let Some(monitor) = app.primary_monitor()? else {
        return Ok(None);
    };
    let area = work_area(&monitor);
    let scale = monitor.scale_factor();
    Ok(Some((default_spot(area, scale), area, scale)))
}

fn area_at<R: Runtime>(app: &AppHandle<R>, at: AvatarPoint) -> Option<Area> {
    screen_at(at, screens(app).ok()?).map(|screen| screen.area)
}

/// The work area of each screen. On the Mac it also keeps clear of the
/// notch, which the work area reaches with the menu bar hidden.
#[cfg(target_os = "macos")]
fn screens<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Vec<Screen>> {
    match motion::safe_screens() {
        Some(screens) => Ok(screens),
        None => work_areas(app),
    }
}

#[cfg(not(target_os = "macos"))]
fn screens<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Vec<Screen>> {
    work_areas(app)
}

fn work_areas<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Vec<Screen>> {
    Ok(app
        .available_monitors()?
        .iter()
        .map(|monitor| Screen {
            area: work_area(monitor),
            scale: monitor.scale_factor(),
        })
        .collect())
}

fn work_area(monitor: &tauri::Monitor) -> Area {
    let work = monitor.work_area();
    Area {
        x: f64::from(work.position.x),
        y: f64::from(work.position.y),
        width: f64::from(work.size.width),
        height: f64::from(work.size.height),
    }
}

fn spot<R: Runtime>(app: &AppHandle<R>) -> AvatarSpot {
    app.try_state::<Arc<Thingy>>()
        .map(|thingy| thingy.avatar_spot())
        .unwrap_or_default()
}

/// Whether the setting keeps the avatar up.
fn wanted<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<Arc<Thingy>>()
        .is_some_and(|thingy| thingy.show_avatar())
}

#[cfg(test)]
#[path = "../tests/voice_avatar.rs"]
mod tests;
