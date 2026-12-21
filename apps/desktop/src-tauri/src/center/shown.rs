//! Which chat each webview shows: the bar's own and the command center
//! window's in `Shown`, so notices for what is on screen stay quiet. Entry
//! points: `remember_for`, `on_screen`.

use super::window::is_center;
use crate::thingy::Thingy;
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};
use tauri::{Manager, Runtime, WebviewWindow};

/// Which webview a chat command came from. Each keeps its own current chat:
/// the bar's lives in `Thingy`, the window's in `Shown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holder {
    Bar,
    Center,
}

/// The holder for a webview label: the command center window, or the bar
/// for anything else.
fn holder(label: &str) -> Holder {
    if is_center(label) {
        Holder::Center
    } else {
        Holder::Bar
    }
}

/// What a command center window shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Showing {
    pub(crate) session: Option<String>,
}

/// Each command center window's current chat, by window label, apart from
/// the bar's.
#[derive(Debug, Default)]
pub(crate) struct Shown(Mutex<HashMap<String, Showing>>);

impl Shown {
    fn windows(&self) -> MutexGuard<'_, HashMap<String, Showing>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Window `label`'s entry, to change its chat.
    pub(crate) fn window<'a>(&'a self, label: &'a str) -> ShownIn<'a> {
        ShownIn { shown: self, label }
    }

    /// What window `label` shows; nothing for a window that never said.
    pub(crate) fn get(&self, label: &str) -> Showing {
        self.windows().get(label).cloned().unwrap_or_default()
    }

    /// Forgets window `label`'s chat, when it closes.
    pub(crate) fn clear(&self, label: &str) {
        self.windows().remove(label);
    }

    /// Leaves session `id` in every window that shows it.
    pub(crate) fn forget_session(&self, id: &str) {
        for showing in self.windows().values_mut() {
            if showing.session.as_deref() == Some(id) {
                showing.session = None;
            }
        }
    }
}

/// One window's current chat in `Shown`.
pub(crate) struct ShownIn<'a> {
    shown: &'a Shown,
    label: &'a str,
}

/// Where a holder keeps its current chat.
trait Current {
    fn set_session(&self, session: Option<String>);
}

impl Current for Thingy {
    fn set_session(&self, session: Option<String>) {
        Thingy::set_session(self, session);
    }
}

impl Current for ShownIn<'_> {
    fn set_session(&self, session: Option<String>) {
        let mut windows = self.shown.windows();
        windows.entry(self.label.to_owned()).or_default().session = session;
    }
}

/// Makes `session`, or none, the holder's current chat. The holder is the
/// webview a command came from, with that window's entry in `Shown` from
/// the app's state.
pub(crate) fn remember_for<R: Runtime>(
    window: &WebviewWindow<R>,
    thingy: &Thingy,
    session: Option<String>,
) {
    let shown = window.state::<Shown>();
    let label = window.label();

    if let Some(id) = session.as_deref()
        && (window.is_focused().unwrap_or(false)
            || (label == crate::bar::LABEL && window.is_visible().unwrap_or(false)))
    {
        crate::notices::notify::dismiss_session(window.app_handle(), id);
    }

    remember_in(holder(label), thingy, &shown.window(label), session);
}

fn remember_in(holder: Holder, bar: &impl Current, shown: &ShownIn<'_>, session: Option<String>) {
    let current: &dyn Current = match holder {
        Holder::Bar => bar,
        Holder::Center => shown,
    };
    current.set_session(session);
}

/// The chat on screen in each place: the bar's only while the bar is open,
/// a command center window's only while that window has focus.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    pub(crate) bar: Option<String>,
    pub(crate) window: Option<String>,
}

/// Whether the chat `id` is on screen in the bar or the window, so its
/// messages need no notice.
pub(crate) fn on_screen(seen: &Seen, id: &str) -> bool {
    seen.bar.as_deref() == Some(id) || seen.window.as_deref() == Some(id)
}

#[cfg(test)]
#[path = "../tests/center_shown.rs"]
mod tests;
