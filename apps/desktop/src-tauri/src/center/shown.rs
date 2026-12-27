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

/// Each command center window's current chat, by window label, apart from
/// the bar's, which lives in `Thingy`.
#[derive(Debug, Default)]
pub(crate) struct Shown(Mutex<HashMap<String, String>>);

impl Shown {
    fn windows(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes `session`, or none, the chat window `label` shows.
    fn set(&self, label: &str, session: Option<String>) {
        match session {
            Some(id) => self.windows().insert(label.to_owned(), id),
            None => self.windows().remove(label),
        };
    }

    /// The chat window `label` shows; none for a window that never said.
    pub(crate) fn get(&self, label: &str) -> Option<String> {
        self.windows().get(label).cloned()
    }

    /// Forgets window `label`'s chat, when it closes.
    pub(crate) fn clear(&self, label: &str) {
        self.windows().remove(label);
    }

    /// Leaves session `id` in every window that shows it.
    pub(crate) fn forget_session(&self, id: &str) {
        self.windows().retain(|_, session| session != id);
    }
}

/// Makes `session`, or none, the current chat of the webview a command came
/// from: a command center window's in `Shown`, the bar's in `Thingy`.
pub(crate) fn remember_for<R: Runtime>(
    window: &WebviewWindow<R>,
    thingy: &Thingy,
    session: Option<String>,
) {
    let label = window.label();

    if let Some(id) = session.as_deref()
        && (window.is_focused().unwrap_or(false)
            || (label == crate::bar::LABEL && window.is_visible().unwrap_or(false)))
    {
        crate::notices::notify::dismiss_session(window.app_handle(), id);
    }

    if is_center(label) {
        window.state::<Shown>().set(label, session);
    } else {
        thingy.set_session(session);
    }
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
