//! Working in the background: the user keeps their pointer, keyboard and
//! front window while the assistant works in another app, the target.
//! Actions go to the target through accessibility (AXPress, AXConfirm,
//! setting a field's text), events posted to its process alone, or, for a
//! page in Chrome, the page's own script. What needs the real pointer or
//! the front, such as a drag, a click no app event reaches, or a spot the
//! user's own window covers, is refused with why, or brings the target
//! forward first when the user's setting allows it. A real click never
//! lands on the user's own window.
//!
//! The mode in force is process-wide, as the input monitor on the main
//! thread reads it: set when a session begins (`begin`), cleared when it
//! ends (`end`).

use serde::{Deserialize, Serialize};
use std::sync::{PoisonError, RwLock};
use thingy_proto::desktop::Work;

/// The user's setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Setting {
    /// Work in the background unless the planner asks otherwise.
    pub on: bool,
    /// When an action needs the front, the target may be brought there
    /// rather than the action refused.
    pub bring_forward: bool,
}

/// How a task works on the Mac.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mode {
    pub work: Work,
    /// The target may come to the front when an action needs it.
    pub bring_forward: bool,
}

impl Mode {
    /// The mode of a task the planner `asked` for, under `setting`. The
    /// planner may ask for the background; it gets the foreground, which
    /// takes the user's front window, only when the setting leaves the
    /// background off or lets the target come forward.
    pub fn of(setting: Setting, asked: Option<Work>) -> Self {
        let work = match (asked, setting.on) {
            (Some(Work::Background), _) => Work::Background,
            (Some(Work::Foreground), on) if !on || setting.bring_forward => Work::Foreground,
            (Some(Work::Foreground), _) => Work::Background,
            (None, true) => Work::Background,
            (None, false) => Work::Foreground,
        };

        Self {
            work,
            bring_forward: setting.bring_forward,
        }
    }

    pub fn background(self) -> bool {
        self.work == Work::Background
    }
}

/// The task working now, for the input monitor and the overlay.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Working {
    pub mode: Mode,
    /// The target app's process, once known.
    pub target: Option<i32>,
    /// The target app's name, for the overlay.
    pub app: Option<String>,
}

/// The setting and the task working now, process-wide in `BOARD`.
#[derive(Debug)]
pub struct Board {
    setting: RwLock<Setting>,
    working: RwLock<Option<Working>>,
}

static BOARD: Board = Board::new();

impl Board {
    pub const fn new() -> Self {
        Self {
            setting: RwLock::new(Setting {
                on: false,
                bring_forward: false,
            }),
            working: RwLock::new(None),
        }
    }

    pub fn set(&self, setting: Setting) {
        *self.setting.write().unwrap_or_else(PoisonError::into_inner) = setting;
    }

    pub fn setting(&self) -> Setting {
        *self.setting.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// A task begins, or the planner changed its mind: its mode from the
    /// setting and what the planner `asked`. A task already working keeps
    /// its target.
    pub fn begin(&self, asked: Option<Work>) -> Mode {
        let mode = Mode::of(self.setting(), asked);
        let mut working = self.working.write().unwrap_or_else(PoisonError::into_inner);
        let (target, app) = working
            .take()
            .map(|was| (was.target, was.app))
            .unwrap_or_default();
        *working = Some(Working { mode, target, app });
        mode
    }

    pub fn end(&self) {
        *self.working.write().unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub fn working(&self) -> Option<Working> {
        self.working
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The task works on app `pid`, named `app` when known, from now on.
    /// Says whether that changed the target.
    pub fn target(&self, pid: i32, app: Option<String>) -> bool {
        let mut working = self.working.write().unwrap_or_else(PoisonError::into_inner);
        let Some(working) = working.as_mut() else {
            return false;
        };
        let changed = working.target != Some(pid);
        working.target = Some(pid);

        if app.is_some() || changed {
            working.app = app;
        }

        changed
    }
}

impl Default for Board {
    fn default() -> Self {
        Self::new()
    }
}

/// Applies the user's setting.
pub fn set(setting: Setting) {
    BOARD.set(setting);
}

/// The user's setting.
pub fn setting() -> Setting {
    BOARD.setting()
}

/// See [`Board::begin`].
pub fn begin(asked: Option<Work>) -> Mode {
    BOARD.begin(asked)
}

/// The task ended.
pub fn end() {
    BOARD.end();
}

/// The task working now.
pub fn working() -> Option<Working> {
    BOARD.working()
}

/// The mode working now; the foreground with no task.
pub fn mode() -> Mode {
    working().map(|working| working.mode).unwrap_or_default()
}

/// See [`Board::target`].
pub fn target(pid: i32, app: Option<String>) -> bool {
    BOARD.target(pid, app)
}

/// The target of a background task, when it has one.
pub fn background_target() -> Option<i32> {
    working()
        .filter(|working| working.mode.background())
        .and_then(|working| working.target)
}

/// An action on the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// A left click once on an element or a point.
    Press,
    /// Any other click: a right click, a double or triple one.
    Click,
    /// A key press.
    Key,
    Scroll,
    /// A drag from one place to another.
    Drag,
}

/// A way an action reaches the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::Display)]
pub enum Route {
    /// The element's own action: AXPress, AXConfirm, AXCancel, focus.
    #[strum(serialize = "accessibility")]
    Accessibility,
    /// Events posted to the target's process alone; the pointer stays.
    #[strum(serialize = "events sent to the app")]
    Posted,
    /// The page's own script in Chrome, for an element of a web page.
    #[strum(serialize = "the page in Chrome")]
    Chrome,
    /// Real input at the front: the pointer moves there and back, and keys
    /// go to the app in front.
    #[strum(serialize = "real input")]
    Real,
}

/// Where the action lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Place {
    /// An element of a page in Chrome.
    pub chrome_page: bool,
    /// Text in a web page, whose click handler only a real click reaches
    /// in the foreground.
    pub page_text: bool,
}

/// The ways to try `action` at `place` in `mode`, in order. The foreground
/// keeps today's order and ends with real input. The background never
/// ends with real input: past its ways, `fallback` says what follows.
pub fn routes(mode: Mode, action: Action, place: Place) -> Vec<Route> {
    use Route::*;

    match (mode.work, action) {
        (_, Action::Drag) if mode.background() => Vec::new(),
        (_, Action::Drag) => vec![Real],
        (Work::Foreground, Action::Press) if place.page_text => vec![Accessibility, Real],
        (Work::Foreground, Action::Press) => vec![Accessibility, Posted, Real],
        (Work::Foreground, Action::Click) if place.page_text => vec![Real],
        (Work::Foreground, Action::Click) => vec![Posted, Real],
        (Work::Foreground, Action::Key) => vec![Accessibility, Real],
        (Work::Foreground, Action::Scroll) => vec![Posted, Real],
        // Chrome drops many events posted to it while behind; its page
        // takes a click from its own script.
        (Work::Background, Action::Press) if place.chrome_page => {
            vec![Accessibility, Chrome, Posted]
        }
        (Work::Background, Action::Press) => vec![Accessibility, Posted],
        (Work::Background, Action::Click) => vec![Posted],
        (Work::Background, Action::Key) => vec![Accessibility, Posted],
        (Work::Background, Action::Scroll) => vec![Posted],
    }
}

/// Why an action in the background was not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The user's own window, of app `by`, is over the spot: a real click
    /// there would land on it.
    Covered { by: String },
    /// Only real input at the front would do it, such as a drag.
    NeedsFront,
}

impl Refusal {
    /// What the reply says, for an action on `what` in `app`.
    pub fn reason(&self, what: &str, app: &str) -> String {
        match self {
            Self::Covered { by } => format!(
                "Did not {what}: Thingy works in the background, and your {by} window covers \
                 that spot in {app}, so a real click would land on it. Tell the user to move \
                 it aside or to let Thingy bring {app} forward."
            ),
            Self::NeedsFront => format!(
                "Did not {what}: Thingy works in the background, and only the real pointer or \
                 keyboard with {app} in front would do it. Tell the user, or ask to bring {app} \
                 forward."
            ),
        }
    }
}

/// What follows when the ways `routes` gave changed nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fallback {
    /// Nothing more: the foreground tried real input already.
    Nothing,
    /// The target comes to the front, then real input.
    BringForward,
    Refuse(Refusal),
}

/// What follows in `mode` when an action's ways changed nothing. `covered`
/// names the app of the user's window over the spot, when one is: the
/// frontmost window there that is neither Thingy's nor the target's.
pub fn fallback(mode: Mode, covered: Option<&str>) -> Fallback {
    match (mode.work, mode.bring_forward, covered) {
        (Work::Foreground, _, _) => Fallback::Nothing,
        (Work::Background, true, _) => Fallback::BringForward,
        (Work::Background, false, Some(by)) => Fallback::Refuse(Refusal::Covered { by: by.into() }),
        (Work::Background, false, None) => Fallback::Refuse(Refusal::NeedsFront),
    }
}

/// A window on screen, for telling whose window is over a spot.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub pid: i32,
    pub app: String,
    pub frame: super::hands::Rect,
}

/// The app of the user's window over `x`, `y` in front of the target's
/// window there: the frontmost window at the spot, when it is neither
/// Thingy's (`own`) nor the `target`'s. `windows` are frontmost first.
pub fn covered_by(windows: &[Shown], target: i32, own: i32, x: f64, y: f64) -> Option<String> {
    let front = windows
        .iter()
        .find(|window| window.pid != own && window.frame.holds(x, y))?;
    let targets = windows
        .iter()
        .any(|window| window.pid == target && window.frame.holds(x, y));

    (front.pid != target && targets).then(|| front.app.clone())
}

/// The ways to type in `mode`, of the foreground's `ways`: the background
/// leaves out real keys, which go to the user's front app.
pub fn typing_ways(mode: Mode, ways: Vec<super::hands::Way>) -> Vec<super::hands::Way> {
    match mode.work {
        Work::Foreground => ways,
        Work::Background => ways
            .into_iter()
            .filter(|way| *way != super::hands::Way::RealKeys)
            .collect(),
    }
}

#[cfg(test)]
#[path = "../tests/desktop_background.rs"]
mod tests;
