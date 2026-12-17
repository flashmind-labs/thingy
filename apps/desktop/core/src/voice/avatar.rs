//! The avatar's geometry and clicks, free of its window: where the robot
//! sits on a screen, which corner of its window holds it, where it docks
//! for live mode and sits beside the bar, and what a press on it makes.
//! The shell owns the window and moves it there.

#[cfg(target_os = "macos")]
pub mod motion;

use crate::state::AvatarPoint;
use dpi::{PhysicalPosition, PhysicalSize};
use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// The robot's square, in logical pixels: the 56 px robot and room for its
/// bob, its antenna's ping and its shadow.
pub const CELL: f64 = 72.0;
/// Gap between the robot's square and the screen's corner it starts in.
pub const MARGIN: f64 = 12.0;
/// The longest press that is still a click.
const CLICK_FOR: Duration = Duration::from_millis(300);
/// How far, in logical pixels, the window may move under a press that is
/// still a click.
pub const CLICK_SLOP: f64 = 4.0;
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
    pub fn contains(self, at: AvatarPoint) -> bool {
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
pub struct Place {
    /// Where Thingy last put the window, so its own moves are told from the
    /// user's.
    pub placed: Option<PhysicalPosition<i32>>,
    /// The robot's spot now, ahead of the saved one while a drag goes on.
    pub spot: Option<AvatarPoint>,
    /// The page's shape, which `fit` last placed.
    pub tab: bool,
    pub corner: Corner,
    /// Counts the user's moves, so only the last one of a drag is saved.
    pub moves: u64,
    /// The screen it is docked at the top of, in live mode: all of it, the
    /// menu bar too.
    pub docked: Option<Area>,
    /// That screen's notch.
    pub notch: Option<Notch>,
    /// The glide under way: its number, and where it lands, which a new
    /// size moves while it goes.
    pub glide: Option<(u64, PhysicalPosition<i32>)>,
    /// Counts glides, so a newer one stops the one before.
    pub glides: u64,
    /// The drag's last moves, newest last.
    pub drag: VecDeque<(Instant, AvatarPoint)>,
    /// Something waits for the mouse button to come up after a drag.
    pub watching: bool,
    /// The page is throwing it: a late move of the window from a frame
    /// before is not the user's.
    pub thrown: bool,
    /// When the page last moved it in a throw.
    pub thrown_at: Option<Instant>,
    /// The press on the robot not let go yet.
    pub press: Option<Press>,
    /// Whether the bar was up when the robot was pressed. A press may take
    /// the bar's focus, which hides it, before the click is let go.
    pub bar_at_press: bool,
    /// The clicks on the robot in a row.
    pub clicks: ClickRun,
    /// Where the robot sits beside the bar while it is up: its centre, in
    /// physical pixels. The spot stays as it was, to go back to.
    pub beside: Option<AvatarPoint>,
    /// Counts the bar's showings and hidings, so the robot joins only the
    /// bar still up.
    pub bar_turns: u64,
    #[cfg(target_os = "macos")]
    pub motion_id: u64,
    pub native: bool,
    pub suppress_click: bool,
}

impl Avatar {
    pub fn place(&self) -> MutexGuard<'_, Place> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Place {
    /// Whether Thingy holds the robot where it is, so the user cannot drag
    /// or throw it: tucked, docked, beside the bar or gliding.
    pub fn held(&self) -> bool {
        self.tab || self.docked.is_some() || self.beside.is_some() || self.glide.is_some()
    }
}

/// Whether the user asked the system for less motion.
#[cfg(target_os = "macos")]
pub fn reduce_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(not(target_os = "macos"))]
pub fn reduce_motion() -> bool {
    false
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

/// What AppKit says of the top of a screen, in its points, with the origin
/// at the bottom left of the main screen: the whole screen, the part the
/// menu bar and the Dock leave, how far down the camera housing reaches,
/// and how wide the menu bar is left and right of it. One reading serves
/// every window Thingy puts near the top of a screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    pub frame: Area,
    pub visible: Area,
    /// `safeAreaInsets().top`: the housing's height, or 0 without one.
    pub inset: f64,
    /// The widths of `auxiliaryTopLeftArea` and `auxiliaryTopRightArea`.
    pub left: f64,
    pub right: f64,
}

impl Display {
    /// Reads `screen`. Call on the main thread.
    #[cfg(target_os = "macos")]
    pub fn read(screen: &objc2_app_kit::NSScreen) -> Self {
        let area = |r: objc2_core_foundation::CGRect| Area {
            x: r.origin.x,
            y: r.origin.y,
            width: r.size.width,
            height: r.size.height,
        };
        Self {
            frame: area(screen.frame()),
            visible: area(screen.visibleFrame()),
            inset: screen.safeAreaInsets().top,
            left: screen.auxiliaryTopLeftArea().size.width,
            right: screen.auxiliaryTopRightArea().size.width,
        }
    }

    /// The notch's left edge from the screen's, and its size; none on a
    /// screen without one, such as an external display.
    pub fn notch(&self) -> Option<(f64, Notch)> {
        let width = self.frame.width - self.left - self.right;
        (self.inset > 0.0 && width > 0.0 && self.left > 0.0).then_some((
            self.left,
            Notch {
                width,
                height: self.inset,
            },
        ))
    }

    /// The highest a window may reach: the top of what the menu bar
    /// leaves, and never above the housing's bottom, even with the menu
    /// bar hidden or a full-screen app, when the visible part reaches the
    /// top.
    pub fn safe_top(&self) -> f64 {
        let top = self.frame.y + self.frame.height;
        (self.visible.y + self.visible.height).min(top - self.inset)
    }

    /// The visible part clear of the notch, in points from the top left of
    /// the main screen, which is `main_height` high.
    pub fn safe_area(&self, main_height: f64) -> Area {
        let top = self.safe_top();
        Area {
            x: self.visible.x,
            y: main_height - top,
            width: self.visible.width,
            height: top - self.visible.y,
        }
    }

    /// The top of the screen, for docking live mode around its notch.
    pub fn dock(&self) -> DockScreen {
        DockScreen {
            x: self.frame.x,
            width: self.frame.width,
            top: self.frame.y + self.frame.height,
            notch: self.notch(),
        }
    }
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

#[cfg(test)]
#[path = "../tests/voice/avatar.rs"]
mod tests;
