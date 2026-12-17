//! The screen a Mac in live mode pushes as it changes (`desktop::Push`):
//! the newest one is kept per linked Mac, with the newest picture of it,
//! the planner reads it instead of asking, and after each action it waits
//! for the push that shows what the action did, then tells the model what
//! changed, or that nothing did.

use super::fast::Expected;
use crate::protocol::desktop::{Frame, KeyPress, ScreenUpdate};
use std::{
    fmt::Write,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::watch,
    time::{Instant, timeout_at},
};

/// How long a page gets to load after an open or Return in a browser.
pub(crate) const PAGE_LIMIT: Duration = Duration::from_secs(5);
/// How long the screen must stay quiet after a change before it counts
/// as settled, by kind of action.
const SETTLE: Duration = Duration::from_millis(300);
const SETTLE_SHORT: Duration = Duration::from_millis(150);
/// The longest an action that is not a page load waits for a change.
const CLICK_LIMIT: Duration = Duration::from_millis(1500);
const KEY_LIMIT: Duration = Duration::from_millis(1000);
const TYPE_LIMIT: Duration = Duration::from_millis(500);
const SCROLL_LIMIT: Duration = Duration::from_millis(600);
/// Apps whose front window shows a web page.
const BROWSERS: &[&str] = &[
    "Google Chrome",
    "Chrome",
    "Safari",
    "Arc",
    "Brave Browser",
    "Microsoft Edge",
    "Firefox",
    "Chromium",
];

/// The newest screen one Mac pushed, while it pushes.
#[derive(Debug)]
pub(crate) struct Screens {
    newest: watch::Sender<Option<Seen>>,
    /// Counts updates across the Mac's streams, so a newer one is larger.
    count: AtomicU64,
    /// A fast pick made while the user paused, for the turn that follows.
    expected: Mutex<Option<Expected>>,
}

/// An update as the server got it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Seen {
    /// Its place among every update from this Mac.
    pub version: u64,
    /// The update, without its picture.
    pub update: ScreenUpdate,
    /// The newest picture of the screen: the update's own, else the one
    /// before it, from the same stream. Shared, as every wait clones it.
    pub frame: Option<Arc<Frame>>,
}

impl Seen {
    /// The count of its picture on the stream.
    fn picture(&self) -> Option<u64> {
        self.frame.as_ref().map(|frame| frame.seq)
    }
}

impl Default for Screens {
    fn default() -> Self {
        Self {
            newest: watch::Sender::new(None),
            count: AtomicU64::new(0),
            expected: Mutex::new(None),
        }
    }
}

impl Screens {
    /// Keeps `update` as the newest, with its picture, or the last one when
    /// it carries none.
    pub(crate) fn push(&self, mut update: ScreenUpdate) {
        let version = self.count.fetch_add(1, Ordering::Relaxed) + 1;
        let pictured = update.frame.take().map(Arc::new);
        self.newest.send_modify(|newest| {
            let frame = pictured.or_else(|| newest.as_ref().and_then(|seen| seen.frame.clone()));
            *newest = Some(Seen {
                version,
                update,
                frame,
            });
        });
    }

    /// Keeps `expected` for the turn that follows, in place of the last.
    pub(crate) fn expect(&self, expected: Expected) {
        *self.expected.lock().unwrap_or_else(PoisonError::into_inner) = Some(expected);
    }

    /// The pick made ahead for `said` on screen `version`, when one was.
    pub(crate) fn expected(&self, said: &str, version: u64) -> Option<Expected> {
        self.expected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .filter(|expected| expected.fits(said, version))
    }

    /// The Mac stopped pushing: what it pushed last may be stale now.
    pub(crate) fn clear(&self) {
        self.newest.send_replace(None);
    }

    /// The newest update, while the Mac pushes.
    pub(crate) fn newest(&self) -> Option<Seen> {
        self.newest.borrow().clone()
    }

    /// Waits as `wait` says for an update newer than `before` (none: any
    /// update) to show what an action did, and says what came.
    pub(crate) async fn after(&self, before: Option<&Seen>, wait: Wait) -> Waited {
        let started = Instant::now();
        let mut deadline = started + wait.limit;
        let mut newest = self.newest.subscribe();
        let since = before.map_or(0, |seen| seen.version);
        let picture = before.and_then(Seen::picture);
        let before = before.map(|seen| &seen.update);
        let mut last: Option<Seen> = None;
        let take = |current: &Option<Seen>, last: &mut Option<Seen>| match current {
            Some(seen) if seen.version > since => {
                *last = Some(seen.clone());
                true
            }
            _ => false,
        };
        take(&newest.borrow_and_update(), &mut last);

        // Until the wanted change came, or the time is up.
        loop {
            if let Some(seen) = &last {
                if seen.update.loading {
                    // A page started loading: it gets a page's time.
                    deadline = deadline.max(started + PAGE_LIMIT);
                } else if wait.until == Until::Any || navigated(before, &seen.update) {
                    break;
                }
            }

            match timeout_at(deadline, newest.changed()).await {
                Ok(Ok(())) => {
                    take(&newest.borrow_and_update(), &mut last);
                }
                Ok(Err(_)) | Err(_) => return Waited::ended(before, picture, last, started),
            }
        }

        // Then until it held still a moment, so the result is whole.
        loop {
            let quiet = (Instant::now() + wait.settle).min(deadline);

            match timeout_at(quiet, newest.changed()).await {
                Ok(Ok(())) => {
                    take(&newest.borrow_and_update(), &mut last);
                }
                Ok(Err(_)) | Err(_) => break,
            }
        }

        Waited::ended(before, picture, last, started)
    }
}

/// How long an action waits for the screen, and for what.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Wait {
    pub limit: Duration,
    /// How long the screen must stay quiet once it changed.
    pub settle: Duration,
    pub until: Until,
}

/// What counts as the change an action waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Until {
    /// Any change.
    Any,
    /// Another app, window, page title or address: an open or a page load.
    Navigated,
}

/// What a wait saw.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Waited {
    /// The newest update the wait got, when one came.
    pub after: Option<Seen>,
    pub took: Duration,
    pub how: How,
}

/// How a wait ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub(crate) enum How {
    /// Another app, window, title or address, done loading.
    Navigated,
    /// Something else changed.
    Changed,
    /// A page was still loading when the time ran out.
    Loading,
    /// Only the picture changed: the elements read the same.
    Pictured,
    /// Nothing changed.
    Nothing,
}

impl Waited {
    fn ended(
        before: Option<&ScreenUpdate>,
        picture: Option<u64>,
        after: Option<Seen>,
        started: Instant,
    ) -> Self {
        let how = match &after {
            None => How::Nothing,
            Some(seen) if seen.update.loading => How::Loading,
            Some(seen) if navigated(before, &seen.update) => How::Navigated,
            Some(seen) if before.is_some_and(|before| same(before, &seen.update)) => {
                if seen.picture() != picture {
                    How::Pictured
                } else {
                    How::Nothing
                }
            }
            Some(_) => How::Changed,
        };
        Self {
            after,
            took: started.elapsed(),
            how,
        }
    }
}

/// Whether `after` shows another app, window, page title or address than `before`.
fn navigated(before: Option<&ScreenUpdate>, after: &ScreenUpdate) -> bool {
    let Some(before) = before else {
        return true;
    };

    before.tree.app != after.tree.app
        || before.tree.window != after.tree.window
        || before.url != after.url
}

/// Whether two updates show the same thing.
fn same(a: &ScreenUpdate, b: &ScreenUpdate) -> bool {
    a.tree.app == b.tree.app
        && a.tree.window == b.tree.window
        && a.tree.text == b.tree.text
        && a.url == b.url
        && a.focused == b.focused
        && a.loading == b.loading
}

/// What kind of action ran, for how long it waits and what a lack of
/// change likely means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub(crate) enum Action {
    Open,
    /// Return on its own, which submits.
    Return,
    Key,
    Click,
    Type,
    Scroll,
}

impl Action {
    /// The kind of a key press.
    pub(crate) fn key(press: &KeyPress) -> Self {
        if press.key == "return" && press.modifiers.is_empty() {
            Self::Return
        } else {
            Self::Key
        }
    }

    /// How long this action waits on the screen `before` it.
    pub(crate) fn wait(self, before: Option<&ScreenUpdate>) -> Wait {
        let page = Wait {
            limit: PAGE_LIMIT,
            settle: SETTLE,
            until: Until::Navigated,
        };
        let any = |limit, settle| Wait {
            limit,
            settle,
            until: Until::Any,
        };

        match self {
            Self::Open => page,
            Self::Return if before.is_some_and(in_browser) => page,
            Self::Return | Self::Key => any(KEY_LIMIT, SETTLE),
            Self::Click => any(CLICK_LIMIT, SETTLE),
            Self::Type => any(TYPE_LIMIT, SETTLE_SHORT),
            Self::Scroll => any(SCROLL_LIMIT, SETTLE_SHORT),
        }
    }
}

/// Whether a browser is in front.
fn in_browser(update: &ScreenUpdate) -> bool {
    update.url.is_some() || BROWSERS.contains(&update.tree.app.as_str())
}

/// What the address bar holds while it has focus.
pub(crate) fn address_bar(update: &ScreenUpdate) -> Option<&str> {
    let focused = update.focused.as_deref()?;
    let lower = focused.to_lowercase();
    let is_bar = lower.starts_with("text field")
        && (lower.contains("address") || lower.contains("smart search"));

    if !is_bar {
        return None;
    }

    let (_, value) = focused.split_once(" = \"")?;
    Some(value.strip_suffix('"').unwrap_or(value)).filter(|value| !value.trim().is_empty())
}

/// What to try when Return in the address bar opened nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Retry {
    /// Press Return once more.
    Return,
    /// Open the address the bar holds.
    Open(String),
}

/// The next try after Return in a browser's address bar, `tries` in:
/// while the bar still holds what it held before and no page opened,
/// Return once more, then open the address itself.
pub(crate) fn retry(before: Option<&Seen>, waited: &Waited, tries: u8) -> Option<Retry> {
    let before = &before?.update;
    let typed = address_bar(before)?;

    if matches!(waited.how, How::Navigated | How::Loading) {
        return None;
    }

    let still = waited
        .after
        .as_ref()
        .map_or(Some(typed), |seen| address_bar(&seen.update));

    if still != Some(typed) {
        return None;
    }

    match tries {
        0 => Some(Retry::Return),
        1 => web_address(typed).map(Retry::Open),
        _ => None,
    }
}

/// `typed` as a full web address, when it reads as one.
pub(crate) fn web_address(typed: &str) -> Option<String> {
    let typed = typed.trim();

    if typed.contains("://") {
        return Some(typed.to_owned());
    }

    let host = typed.split('/').next().unwrap_or_default();
    let looks = !typed.contains(' ')
        && host.contains('.')
        && host
            .rsplit('.')
            .next()
            .is_some_and(|tld| tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()));
    looks.then(|| format!("https://{typed}"))
}

/// What the model is told after `action`: what changed on the screen, or
/// that nothing did and why that may be.
pub(crate) fn feedback(action: Action, before: Option<&Seen>, waited: &Waited) -> String {
    let ms = waited.took.as_millis();
    let before = before.map(|seen| &seen.update);
    let changes = match &waited.after {
        Some(_) if waited.how == How::Pictured => {
            vec![format!(
                "the picture changed, the listed elements did not{}",
                pictured_only(action)
            )]
        }
        Some(after) if waited.how != How::Nothing => changes(before, &after.update),
        _ => Vec::new(),
    };

    if changes.is_empty() {
        let mut text = format!("nothing on the screen changed within {ms} ms");
        let _ = write!(text, "; {}", guess(action, before));
        return text;
    }

    format!("after {ms} ms {}", changes.join("; "))
}

/// What a change of the picture alone means after `action`. A scroll or a
/// click that worked moves or changes listed elements, whose places are
/// listed too; a scrollbar flashing or a hover is only the picture.
fn pictured_only(action: Action) -> &'static str {
    match action {
        Action::Scroll => ", so it did not scroll; never say it scrolled",
        Action::Click => ", so the click may not have landed; look before clicking again",
        _ => "",
    }
}

/// Whether `action` changed nothing it should have, as `waited` saw: the
/// lines after it, which counted on it, are skipped and the model asked
/// again.
pub(crate) fn unchanged(action: Action, how: How) -> bool {
    match how {
        How::Nothing => matches!(action, Action::Click | Action::Return | Action::Scroll),
        // A hover changes only pixels: a click whose listed elements stayed
        // may not have landed, so the lines after it, such as done, wait
        // for a look. A click on a canvas costs one more ask.
        How::Pictured => matches!(action, Action::Scroll | Action::Click),
        How::Navigated | How::Changed | How::Loading => false,
    }
}

/// The changes from `before` to `after`, as short phrases.
fn changes(before: Option<&ScreenUpdate>, after: &ScreenUpdate) -> Vec<String> {
    let mut changes = Vec::new();
    let Some(before) = before else {
        return vec![format!("the screen shows {}", place(after))];
    };

    if before.tree.app != after.tree.app {
        changes.push(format!(
            "{} is in front (was {})",
            after.tree.app, before.tree.app
        ));
    }

    if before.tree.window != after.tree.window {
        match after.tree.window.as_deref() {
            Some(window) => changes.push(format!("the window is \"{window}\"")),
            None => changes.push("no window has focus".to_owned()),
        }
    }

    if before.url != after.url
        && let Some(url) = &after.url
    {
        changes.push(format!("the page is {url}"));
    }

    if after.loading {
        changes.push("the page is still loading".to_owned());
    }

    if before.focused != after.focused
        && let Some(focused) = &after.focused
    {
        // Focus can come back to an element the action never touched, as
        // when a click on the front tab hands the keyboard back to the
        // page: it reads as before, so it says nothing about the action.
        let untouched = before.tree.app == after.tree.app
            && before.tree.window == after.tree.window
            && before.tree.text.contains(focused.as_str());

        if untouched {
            changes.push(format!(
                "focus went back to {focused}, which reads as it did before, so the action \
                 did not change it"
            ));
        } else {
            changes.push(format!("focus is on {focused}"));
        }
    }

    if changes.is_empty() && before.tree.text != after.tree.text {
        changes.push("the listed elements changed".to_owned());
    }

    changes
}

/// Where the screen is, in a few words.
fn place(update: &ScreenUpdate) -> String {
    let mut text = update.tree.app.clone();

    if let Some(window) = &update.tree.window {
        let _ = write!(text, ", window \"{window}\"");
    }

    if let Some(url) = &update.url {
        let _ = write!(text, ", page {url}");
    }

    text
}

/// Why `action` may have changed nothing.
fn guess(action: Action, before: Option<&ScreenUpdate>) -> String {
    match action {
        Action::Return => match before.and_then(address_bar) {
            Some(typed) => format!(
                "the address bar still shows \"{typed}\", so no page opened; write open with \
                 the full address instead"
            ),
            None => "Return may not have reached a field; check what has focus".to_owned(),
        },
        // Opening what is already in front changes nothing: opening it
        // again would not either.
        Action::Open => {
            "it may already be in front, or still starting; look again rather than open it again"
                .to_owned()
        }
        Action::Click => {
            "the click may have missed or the app ignored it; try another element, or look"
                .to_owned()
        }
        Action::Type => "the text may not have gone into a field; click the field first".to_owned(),
        Action::Key => "the app may not use this key here".to_owned(),
        Action::Scroll => "it did not scroll; there may be nothing more to scroll there".to_owned(),
    }
}

#[cfg(test)]
#[path = "../../tests/agent_planner_screen.rs"]
mod tests;
