//! What carries out a session's requests on this computer: the Mac's
//! screen, keyboard and mouse, or on another system a stand-in that says
//! it cannot.

use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use thingy_proto::desktop::{Held, Permission, Permissions, Reply, Request, ScreenUpdate, Tree};

/// A place on screen in global points, from the main display's top left corner.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
}

/// A request's reply and, for a click or a scroll, where it landed.
#[derive(Debug)]
pub struct Handled {
    pub reply: Reply,
    pub at: Option<Spot>,
}

impl From<Reply> for Handled {
    fn from(reply: Reply) -> Self {
        Self { reply, at: None }
    }
}

/// One session's hands. Every call blocks, so the session runs them off
/// the async workers, one at a time.
pub trait Hands: Send + 'static {
    fn handle(&mut self, request: Request) -> Handled;
}

/// This computer's hands for a new session.
pub fn new() -> Box<dyn Hands> {
    #[cfg(target_os = "macos")]
    return Box::new(super::mac::Session::default());
    #[cfg(not(target_os = "macos"))]
    return Box::new(Elsewhere);
}

/// Runs one request on this computer's hands outside any session, as an
/// instant command does. Blocks.
pub fn run_here(request: Request) -> Reply {
    super::journal::handle(new().as_mut(), request).reply
}

/// The process of the app in front, when known.
pub fn front_pid() -> Option<i32> {
    #[cfg(target_os = "macos")]
    return super::mac::front_pid();
    #[cfg(not(target_os = "macos"))]
    return None;
}

/// How many times the action running was told to stop, by Stop, Escape or
/// the user taking over. Long actions, such as typing, look between keys.
static ABORTS: AtomicU64 = AtomicU64::new(0);

/// Stops the action running now at its next key, before anything reaches
/// the server.
pub fn abort() {
    ABORTS.fetch_add(1, Ordering::SeqCst);
}

/// The count of `abort` calls, to compare with `aborted_since`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn aborts() -> u64 {
    ABORTS.load(Ordering::SeqCst)
}

/// Whether `abort` was called since `aborts` said `started`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn aborted_since(started: u64) -> bool {
    aborts() != started
}

/// Where the pointer is on the main display, in points.
pub fn pointer() -> Option<(f64, f64)> {
    #[cfg(target_os = "macos")]
    return super::mac::pointer();
    #[cfg(not(target_os = "macos"))]
    return None;
}

/// A rectangle in global points.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Rect {
    pub fn holds(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }

    fn same(&self, other: &Rect) -> bool {
        [
            (self.x, other.x),
            (self.y, other.y),
            (self.width, other.width),
            (self.height, other.height),
        ]
        .iter()
        .all(|(a, b)| (a - b).abs() < 1.0)
    }
}

/// Thingy's windows that let every click through, such as the overlay's
/// ring, by window number: a click under them lands on the app below.
static CLICK_THROUGH: Mutex<Vec<i64>> = Mutex::new(Vec::new());

/// Notes that window `number` of Thingy's lets every click through.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn lets_clicks_through(number: i64) {
    let mut through = CLICK_THROUGH.lock().unwrap_or_else(PoisonError::into_inner);

    if number > 0 && !through.contains(&number) {
        through.push(number);
    }
}

/// The numbers of Thingy's windows that let every click through.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn click_through() -> Vec<i64> {
    CLICK_THROUGH
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Thingy's windows in `windows` (frontmost first, every layer) that would
/// take a real click meant for window `target`: those of `own` in front of
/// it, leaving out the ones in `through` and one as large as the `screen`,
/// which let clicks through. A window behind the target, such as Thingy's
/// main window under Chrome, takes nothing. Without a target window, every
/// one of Thingy's counts.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn blockers(
    windows: &[AppWindow],
    own: i32,
    target: Option<i64>,
    through: &[i64],
    screen: Option<Rect>,
) -> Vec<AppWindow> {
    windows
        .iter()
        .take_while(|window| Some(window.number) != target)
        .filter(|window| window.pid == own && !through.contains(&window.number))
        .filter(|window| !screen.is_some_and(|screen| window.frame.same(&screen)))
        .copied()
        .collect()
}

/// Whether one of `blockers` is over the point `x`, `y`: a real click
/// there would land on Thingy.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn covers(blockers: &[AppWindow], x: f64, y: f64) -> bool {
    blockers.iter().any(|window| window.frame.holds(x, y))
}

/// Where in `area` a real click lands on it and not on one of
/// `blockers`: its centre when that is free, else the first free one of a
/// few points spread over it, nearer the middle first. `None` when all are
/// covered.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn free_point(area: Rect, blockers: &[AppWindow]) -> Option<(f64, f64)> {
    const SPOTS: [(f64, f64); 13] = [
        (0.5, 0.5),
        (0.25, 0.5),
        (0.75, 0.5),
        (0.5, 0.25),
        (0.5, 0.75),
        (0.25, 0.25),
        (0.75, 0.25),
        (0.25, 0.75),
        (0.75, 0.75),
        (0.1, 0.5),
        (0.9, 0.5),
        (0.5, 0.1),
        (0.5, 0.9),
    ];

    SPOTS
        .iter()
        .map(|(across, down)| (area.x + area.width * across, area.y + area.height * down))
        .find(|(x, y)| !covers(blockers, *x, *y))
}

/// The largest parent a click on a point may press in place of what is
/// under it, in points: the size of a button or a list row. A parent
/// barely larger than what was hit, by `PARENT_MARGIN` on each side, may
/// also be pressed.
const PARENT_MAX: (f64, f64) = (320.0, 160.0);
const PARENT_MARGIN: f64 = 24.0;

/// Whether a click at a point that hit an element with frame `hit` may
/// press its parent with frame `parent` instead. Pressing a web page's
/// element clicks its centre, so a large parent, such as a post holding the
/// Like button that was hit, would click the middle of the post.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn may_press_parent(hit: Option<Rect>, parent: Option<Rect>) -> bool {
    let Some(parent) = parent else {
        return false;
    };

    if parent.width <= PARENT_MAX.0 && parent.height <= PARENT_MAX.1 {
        return true;
    }

    hit.is_some_and(|hit| {
        parent.x >= hit.x - PARENT_MARGIN
            && parent.y >= hit.y - PARENT_MARGIN
            && parent.x + parent.width <= hit.x + hit.width + PARENT_MARGIN
            && parent.y + parent.height <= hit.y + hit.height + PARENT_MARGIN
    })
}

/// What a try at a click changed: nothing, only the wider glance of the
/// window (frames and far elements, as a hover or the page moving does),
/// or what a click should change (the target and what it holds, focus,
/// the window's title, windows and menus).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Nothing,
    Glance,
    Marks,
}

impl Change {
    /// Whether a click posted to the app landed. The pointer moving over
    /// a page highlights what is under it, so a glance that changed is no
    /// landing: the real click follows.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn posted_landed(self) -> bool {
        self == Self::Marks
    }

    /// Whether anything changed, for a press, a real click or a scroll.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn any(self) -> bool {
        self != Self::Nothing
    }
}

/// Whether a click on an element with `role` that pressing did not settle
/// goes straight to a real click: text inside a web page, such as a post's
/// text, which opens the post only through the page's own click handler,
/// which a click posted to the browser alone does not reach.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn real_click_first(role: Option<&str>, in_web_page: bool) -> bool {
    in_web_page && role == Some("AXStaticText")
}

/// An app window on screen: its owner, its number and its frame.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppWindow {
    pub pid: i32,
    pub number: i64,
    pub frame: Rect,
}

/// The frontmost of `windows` (frontmost first) at `x`, `y` that is not
/// one of this app's (`own`): where a click there is for.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn window_at(windows: &[AppWindow], own: i32, x: f64, y: f64) -> Option<AppWindow> {
    windows
        .iter()
        .find(|window| window.pid != own && window.frame.holds(x, y))
        .copied()
}

/// The window of `pid` an event at `x`, `y` is for: its frontmost one
/// there, else its frontmost one.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn window_of(windows: &[AppWindow], pid: i32, x: f64, y: f64) -> Option<i64> {
    let owned = || windows.iter().filter(|window| window.pid == pid);
    owned()
        .find(|window| window.frame.holds(x, y))
        .or_else(|| owned().next())
        .map(|window| window.number)
}

/// Whether a field that held `before` and now holds `after` took `text`
/// typed into it. Editors differ in line breaks and spaces, so those are
/// compared loosely; when it held `text` already, it must hold it once more.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn typed(text: &str, before: &str, after: &str) -> bool {
    let loose = |text: &str| {
        text.replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\u{a0}', " ")
    };
    let (text, before, after) = (loose(text), loose(before), loose(after));

    if text.is_empty() || after == before || !after.contains(&text) {
        return false;
    }

    !before.contains(&text) || after.matches(&text).count() > before.matches(&text).count()
}

/// How typed keys went into a field that held `before` and now holds `now`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    /// The field shows the text.
    Landed,
    /// The field is as it was: the keys went nowhere, so another way may
    /// type them without doubling them.
    Nothing,
    /// The field changed some other way: typing again could double it.
    Other,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn landing(text: &str, before: &str, now: &str) -> Landing {
    if typed(text, before, now) {
        Landing::Landed
    } else if now == before {
        Landing::Nothing
    } else {
        Landing::Other
    }
}

/// A field's whole text with `text` typed at its end. An empty web field
/// may hold a lone line break, which the text replaces.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn with_typed(before: &str, text: &str) -> String {
    match before {
        "\n" | "\r\n" if !text.starts_with('\n') => text.to_owned(),
        _ => format!("{before}{text}"),
    }
}

/// Whether app `target` must be made the frontmost before acting on it:
/// keys go to the app in front, and Chrome drops keys posted to it while
/// it is behind. Never Thingy (`own`), and not when it is in front already.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn needs_front(front: Option<i32>, target: i32, own: i32) -> bool {
    target > 0 && target != own && front != Some(target)
}

/// A way of typing into a field.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::Display)]
pub enum Way {
    /// Setting the field's selected text or value through accessibility.
    #[strum(serialize = "accessibility")]
    Accessibility,
    /// Key events posted to the field's app alone.
    #[strum(serialize = "keys sent to the app")]
    PostedKeys,
    /// Key events as the keyboard types them, for the app in front.
    #[strum(serialize = "real keys")]
    RealKeys,
}

/// The ways to try, in order, to type `text` into a readable field.
/// A web page's field gets keys first: a value set through accessibility
/// shows in the page, but pages such as React forms do not take it as
/// typed. An address bar takes keys only, as only typed text opens the
/// page on Return, and so does a line break, which Return types.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn typing_ways(in_web_page: bool, address_bar: bool, text: &str) -> Vec<Way> {
    let keys_only = address_bar || text.contains('\n');

    match (keys_only, in_web_page) {
        (true, _) => vec![Way::RealKeys, Way::PostedKeys],
        (false, true) => vec![Way::RealKeys, Way::PostedKeys, Way::Accessibility],
        (false, false) => vec![Way::Accessibility, Way::PostedKeys, Way::RealKeys],
    }
}

/// The process the assistant reads and acts on: the frontmost app `front`,
/// unless it is this app (`own`), then the first owner in `windows`
/// (frontmost first) that is not. Thingy never reads its own windows: their
/// web views abort the app when asked off the main thread.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn working_pid(front: Option<i32>, windows: &[i32], own: i32) -> Option<i32> {
    front
        .into_iter()
        .chain(windows.iter().copied())
        .find(|pid| *pid > 0 && *pid != own)
}

/// The screen as a spoken message carries it, read now or kept from a
/// moment ago when nothing changed since; `None` off a Mac or when it
/// cannot be read. Blocks.
pub fn screen(max_elements: u32) -> Option<Tree> {
    #[cfg(target_os = "macos")]
    return super::mac::screen(max_elements);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = max_elements;
        None
    }
}

/// Watches the screen until `stop` is set or `push` returns false, handing
/// `push` each screen that differs from the last, with what `held` says
/// holds the next action. Off a Mac it returns at
/// once. Blocks.
pub fn watch(
    max_elements: u32,
    stop: &AtomicBool,
    held: &dyn Fn() -> Option<Held>,
    push: &mut dyn FnMut(ScreenUpdate) -> bool,
) {
    #[cfg(target_os = "macos")]
    super::sight::watch(max_elements, stop, held, push);
    #[cfg(not(target_os = "macos"))]
    let _ = (max_elements, stop, held, push);
}

/// Which permissions desktop control needs are granted.
pub fn permissions() -> Permissions {
    #[cfg(target_os = "macos")]
    return super::mac::permissions();
    #[cfg(not(target_os = "macos"))]
    return Permissions::default();
}

/// Asks the system for `permission` and opens its page in its settings.
pub fn request(permission: Permission) {
    #[cfg(target_os = "macos")]
    super::mac::request(permission);
    #[cfg(not(target_os = "macos"))]
    let _ = permission;
}

/// Asks the system for `permission` with its own prompt, opening nothing.
pub fn prompt(permission: Permission) {
    #[cfg(target_os = "macos")]
    super::mac::prompt(permission);
    #[cfg(not(target_os = "macos"))]
    let _ = permission;
}

/// Whether Thingy, and so the commands it runs, may read every file.
pub fn full_disk_allowed() -> bool {
    #[cfg(target_os = "macos")]
    return super::mac::full_disk_allowed();
    #[cfg(not(target_os = "macos"))]
    return false;
}

/// Opens the page of System Settings where Full Disk Access is turned on.
pub fn allow_full_disk() {
    #[cfg(target_os = "macos")]
    super::mac::allow_full_disk();
}

/// The permissions in `granted` that are not.
pub fn missing(granted: Permissions) -> Vec<Permission> {
    let mut missing = Vec::new();

    if !granted.accessibility {
        missing.push(Permission::Accessibility);
    }

    if !granted.screen_recording {
        missing.push(Permission::ScreenRecording);
    }

    missing
}

/// A computer that is not a Mac: it answers what it has, which is no
/// permission, and refuses the rest.
#[cfg(not(target_os = "macos"))]
pub struct Elsewhere;

#[cfg(not(target_os = "macos"))]
impl Hands for Elsewhere {
    fn handle(&mut self, request: Request) -> Handled {
        match request {
            Request::Permissions {} => Reply::Permissions(Permissions::default()).into(),
            _ => Reply::Failed {
                reason: "Only Thingy on a Mac can be used by the assistant.".into(),
                missing: None,
            }
            .into(),
        }
    }
}

#[cfg(test)]
#[path = "../tests/desktop_hands.rs"]
mod tests;
