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
//! off the edges and onto another screen, until it settles
//! (`throw-state.ts`), moving the window every frame with `throw_to`.

#[cfg(target_os = "macos")]
mod motion;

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
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Runtime, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, Window,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

pub const LABEL: &str = "avatar";
/// The robot's square, in logical pixels: the 56 px robot and room for its
/// bob, its antenna's ping and its shadow.
const CELL: f64 = 72.0;
/// Gap between the robot's square and the screen's corner it starts in.
const MARGIN: f64 = 12.0;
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
/// The longest press that is still a click.
const CLICK_FOR: Duration = Duration::from_millis(300);
/// How far, in logical pixels, the window may move under a press that is
/// still a click.
const CLICK_SLOP: f64 = 4.0;
/// A press this soon after a frame of a throw caught the robot in flight.
const CATCH: Duration = Duration::from_millis(150);
/// The gap between the robot's square and the bar beside it, in logical
/// pixels.
const BAR_GAP: f64 = 4.0;
/// The height of the bar's field, in logical pixels: the robot sits level
/// with it, so it stays put while the bar grows under the field.
const BAR_FIELD: f64 = 64.0;
/// Where the system cannot say, the longest wait between two clicks of a
/// double click.
#[cfg_attr(target_os = "macos", allow(dead_code))]
const DOUBLE_CLICK: Duration = Duration::from_millis(500);
/// What every window hears when the setting changes.
pub(crate) const SHOWN_EVENT: &str = "avatar-shown";

const TALK: &str = "avatar-talk";
const HIDE: &str = "avatar-hide";
const OPEN: &str = "avatar-open";

/// The side of the screen the robot is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    #[default]
    Right,
}

/// The half of the screen, top or bottom, the robot is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Top,
    #[default]
    Bottom,
}

/// The window's corner that holds the robot: the one nearest the screen's
/// own corner, so what grows beside it grows towards the middle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Corner {
    pub side: Side,
    pub edge: Edge,
}

/// A screen's work area, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Area {
    fn contains(self, at: AvatarPoint) -> bool {
        (self.x..self.x + self.width).contains(&at.x)
            && (self.y..self.y + self.height).contains(&at.y)
    }
}

/// The notch at the top of a screen, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Notch {
    pub width: f64,
    pub height: f64,
}

/// A screen: its work area and its scale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Screen {
    pub area: Area,
    pub scale: f64,
}

/// The screen whose work area holds `at`, both in physical pixels. Tauri's
/// own lookup by point takes points, not pixels, on the Mac, so on a Retina
/// screen it missed every spot right of or below the screen's logical size.
pub fn screen_at(at: AvatarPoint, screens: impl IntoIterator<Item = Screen>) -> Option<Screen> {
    screens.into_iter().find(|screen| screen.area.contains(at))
}

/// The corner of the window the robot takes with its centre at `at`.
pub fn corner_at(at: AvatarPoint, area: Area) -> Corner {
    let side = if at.x < area.x + area.width / 2.0 {
        Side::Left
    } else {
        Side::Right
    };
    let edge = if at.y < area.y + area.height / 2.0 {
        Edge::Top
    } else {
        Edge::Bottom
    };
    Corner { side, edge }
}

/// Where the robot starts: the bottom right corner of `area`.
pub fn default_spot(area: Area, scale: f64) -> AvatarPoint {
    let inset = (MARGIN + CELL / 2.0) * scale;
    AvatarPoint {
        x: area.x + area.width - inset,
        y: area.y + area.height - inset,
    }
}

/// The window's top left corner for a window `size` big with the robot's
/// centre at `at`, kept inside `area`. Tucked, it is a tab on the side of
/// `area` the robot is on, level with it.
pub fn frame(
    at: AvatarPoint,
    size: PhysicalSize<f64>,
    scale: f64,
    area: Area,
    tab: bool,
) -> PhysicalPosition<f64> {
    let corner = corner_at(at, area);
    let half = CELL / 2.0 * scale;
    let x = match (tab, corner.side) {
        (true, Side::Left) => area.x,
        (true, Side::Right) => area.x + area.width - size.width,
        (false, Side::Left) => at.x - half,
        (false, Side::Right) => at.x + half - size.width,
    };
    let y = match (tab, corner.edge) {
        (true, _) => at.y - size.height / 2.0,
        (false, Edge::Top) => at.y - half,
        (false, Edge::Bottom) => at.y + half - size.height,
    };
    let clamp = |v: f64, lo: f64, span: f64| v.min(lo + span).max(lo);
    PhysicalPosition::new(
        clamp(x, area.x, area.width - size.width).round(),
        clamp(y, area.y, area.height - size.height).round(),
    )
}

/// The window's top left corner for a window `size` big docked in `area`:
/// centred, at its top edge, around the notch.
pub fn dock_frame(size: PhysicalSize<f64>, area: Area) -> PhysicalPosition<f64> {
    let x = area.x + ((area.width - size.width) / 2.0).max(0.0);
    PhysicalPosition::new(x.round(), area.y.round())
}

/// Where a glide from `from` to `to` is after `t` of it, from 0 to 1, eased
/// out so it settles softly.
pub fn glide_step(
    from: PhysicalPosition<f64>,
    to: PhysicalPosition<f64>,
    t: f64,
) -> PhysicalPosition<f64> {
    let t = t.clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t).powi(3);
    PhysicalPosition::new(
        (from.x + (to.x - from.x) * eased).round(),
        (from.y + (to.y - from.y) * eased).round(),
    )
}

/// The robot's centre for a window at `at`, `size` big, with the robot in
/// `corner`: the inverse of `frame` for a robot that is not tucked.
pub fn spot_of(
    at: PhysicalPosition<f64>,
    size: PhysicalSize<f64>,
    scale: f64,
    corner: Corner,
) -> AvatarPoint {
    let half = CELL / 2.0 * scale;
    AvatarPoint {
        x: match corner.side {
            Side::Left => at.x + half,
            Side::Right => at.x + size.width - half,
        },
        y: match corner.edge {
            Edge::Top => at.y + half,
            Edge::Bottom => at.y + size.height - half,
        },
    }
}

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

/// The robot pressed: when, where its window was, and how many of the
/// user's moves it had had.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    pub at: Instant,
    pub window: PhysicalPosition<i32>,
    pub moves: u64,
}

/// The press let go: when, where the window is, how many of the user's
/// moves it has had, and the last frame of a throw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Release {
    pub at: Instant,
    pub window: PhysicalPosition<i32>,
    pub moves: u64,
    pub thrown: Option<Instant>,
}

/// Whether a press let go is a click, which talks: short, with the window
/// left where it was, no drag in between and no throw it caught. `scale`
/// turns `CLICK_SLOP` into physical pixels.
pub fn is_click(press: Press, release: Release, scale: f64) -> bool {
    let short = release.at.saturating_duration_since(press.at) <= CLICK_FOR;
    let slop = CLICK_SLOP * scale;
    let still = f64::from(release.window.x - press.window.x).abs() <= slop
        && f64::from(release.window.y - press.window.y).abs() <= slop;
    let caught = release
        .thrown
        .is_some_and(|frame| frame + CATCH >= press.at);
    short && still && release.moves == press.moves && !caught
}

/// How many clicks in a row a click on the robot makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clicks {
    Single,
    Double,
}

/// Clicks on the robot in a row: when the last single click was let go,
/// which a second one soon after makes a double click.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClickRun {
    last: Option<Instant>,
}

impl ClickRun {
    /// What a click pressed at `press` would make: the second of a double
    /// click when the single click before it was let go at most `interval`
    /// earlier.
    pub fn at(self, press: Instant, interval: Duration) -> Clicks {
        match self.last {
            Some(last) if press.saturating_duration_since(last) <= interval => Clicks::Double,
            _ => Clicks::Single,
        }
    }

    /// A click pressed at `press` and let go at `release`. A third click
    /// starts over rather than making a second double click.
    pub fn click(&mut self, press: Instant, release: Instant, interval: Duration) -> Clicks {
        let clicks = self.at(press, interval);
        self.last = (clicks == Clicks::Single).then_some(release);
        clicks
    }

    /// A press that was no click, a drag or a throw, ends the run.
    pub fn break_off(&mut self) {
        self.last = None;
    }
}

/// A click on the robot: how many in a row, and whether the bar was up when
/// it was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clicked {
    pub clicks: Clicks,
    pub bar: bool,
}

/// The longest wait between the two clicks of a double click, as the user
/// set it for the system.
#[cfg(target_os = "macos")]
pub fn double_click_interval() -> Duration {
    let seconds = objc2_app_kit::NSEvent::doubleClickInterval();
    Duration::try_from_secs_f64(seconds).unwrap_or(DOUBLE_CLICK)
}

#[cfg(not(target_os = "macos"))]
pub fn double_click_interval() -> Duration {
    DOUBLE_CLICK
}

/// The robot's centre beside a bar whose window's top left corner is at
/// `bar`, on a screen of `scale`: just left of it, level with its field.
pub fn beside_bar(bar: PhysicalPosition<f64>, scale: f64) -> AvatarPoint {
    AvatarPoint {
        x: bar.x - (BAR_GAP + CELL / 2.0) * scale,
        y: bar.y + BAR_FIELD / 2.0 * scale,
    }
}

/// Where the avatar goes while live mode is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LivePlace {
    /// Docked at the top of the screen as the pill with the dialogue.
    Dock,
    /// At its spot, as the robot.
    Spot,
}

/// Where the avatar goes for live mode: always the dock, whether the bar is
/// up or not, except for a voice note, which only plays by the robot.
pub fn live_place(note: bool) -> LivePlace {
    if note {
        LivePlace::Spot
    } else {
        LivePlace::Dock
    }
}

/// Where the avatar is, between moves.
#[derive(Default)]
pub struct Avatar(Mutex<Place>);

#[derive(Default)]
struct Place {
    /// Where Thingy last put the window, so its own moves are told from the
    /// user's.
    placed: Option<PhysicalPosition<i32>>,
    /// The robot's spot now, ahead of the saved one while a drag goes on.
    spot: Option<AvatarPoint>,
    /// The page's shape, which `fit` last placed.
    tab: bool,
    corner: Corner,
    /// Counts the user's moves, so only the last one of a drag is saved.
    moves: u64,
    /// The screen it is docked at the top of, in live mode: all of it, the
    /// menu bar too.
    docked: Option<Area>,
    /// That screen's notch.
    notch: Option<Notch>,
    /// The glide under way: its number, and where it lands, which a new
    /// size moves while it goes.
    glide: Option<(u64, PhysicalPosition<i32>)>,
    /// Counts glides, so a newer one stops the one before.
    glides: u64,
    /// The drag's last moves, newest last.
    drag: VecDeque<(Instant, AvatarPoint)>,
    /// Something waits for the mouse button to come up after a drag.
    watching: bool,
    /// The page is throwing it: a late move of the window from a frame
    /// before is not the user's.
    thrown: bool,
    /// When the page last moved it in a throw.
    thrown_at: Option<Instant>,
    /// The press on the robot not let go yet.
    press: Option<Press>,
    /// Whether the bar was up when the robot was pressed. A press may take
    /// the bar's focus, which hides it, before the click is let go.
    bar_at_press: bool,
    /// The clicks on the robot in a row.
    clicks: ClickRun,
    /// Where the robot sits beside the bar while it is up: its centre, in
    /// physical pixels. The spot stays as it was, to go back to.
    beside: Option<AvatarPoint>,
    /// Counts the bar's showings and hidings, so the robot joins only the
    /// bar still up.
    bar_turns: u64,
    #[cfg(target_os = "macos")]
    motion_id: u64,
    native: bool,
    suppress_click: bool,
}

impl Avatar {
    fn place(&self) -> MutexGuard<'_, Place> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Place {
    /// Whether Thingy holds the robot where it is, so the user cannot drag
    /// or throw it: tucked, docked, beside the bar or gliding.
    fn held(&self) -> bool {
        self.tab || self.docked.is_some() || self.beside.is_some() || self.glide.is_some()
    }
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
pub(super) fn state<R: Runtime>(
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

/// Whether the user asked the system for less motion.
#[cfg(target_os = "macos")]
fn reduce_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(not(target_os = "macos"))]
fn reduce_motion() -> bool {
    false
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

        let thrown = match screens(&app) {
            Ok(screens) => Thrown {
                samples: samples(&moves, Instant::now()),
                screens,
                cell: CELL,
                margin: MARGIN,
            },
            Err(e) => {
                log::debug!("reading the screens for a throw: {e}");
                return;
            }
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

/// The menu a right click on the robot opens: Talk, Hide and Open Thingy.
pub fn menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let Some(avatar) = app.get_webview_window(LABEL) else {
        return Ok(());
    };
    let tucked = spot(app).tucked;
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, TALK, "Talk", true, None::<&str>)?,
            &MenuItem::with_id(
                app,
                HIDE,
                if tucked { "Show" } else { "Hide" },
                true,
                None::<&str>,
            )?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, OPEN, "Open Thingy", true, None::<&str>)?,
        ],
    )?;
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
    motion::install(&avatar)?;
    over_full_screen(&avatar);
    Ok(avatar)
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

/// The top of a screen live mode docks on, in AppKit's points: where its
/// left edge is, how wide it is, the height of its top edge, and its notch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockScreen {
    pub x: f64,
    pub width: f64,
    pub top: f64,
    /// The notch's left edge from the screen's, and its size.
    pub notch: Option<(f64, Notch)>,
}

/// The left edge of a docked window `width` wide on `screen`: centred on
/// the notch, or on the screen without one, and never past either side.
pub fn dock_left(screen: DockScreen, width: f64) -> f64 {
    let centre = match screen.notch {
        Some((left, notch)) => screen.x + left + notch.width / 2.0,
        None => screen.x + screen.width / 2.0,
    };
    let most = (screen.x + screen.width - width).max(screen.x);
    (centre - width / 2.0).clamp(screen.x, most).round()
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

    let of = |screen: &NSScreen| {
        let frame = screen.frame();
        let height = screen.safeAreaInsets().top;
        let left = screen.auxiliaryTopLeftArea().size.width;
        let sides = left + screen.auxiliaryTopRightArea().size.width;
        let width = frame.size.width - sides;
        let notch =
            (height > 0.0 && width > 0.0 && left > 0.0).then_some((left, Notch { width, height }));
        DockScreen {
            x: frame.origin.x,
            width: frame.size.width,
            top: frame.origin.y + frame.size.height,
            notch,
        }
    };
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

fn screens<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Vec<Screen>> {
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
