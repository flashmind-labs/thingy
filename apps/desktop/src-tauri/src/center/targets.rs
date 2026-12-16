//! Handing the main window a view to show: what the bar, the tray, a
//! notice or another window asks it to open. Entry point: `open_on`.

use super::window::{LABEL, open};
use crate::error::{CommandError, Result};
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, Emitter, Runtime, State};
use uuid::Uuid;

/// A view of the window that the bar, the tray or another window can hand
/// over to. `Chat { session: None }` is a new chat.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CenterTarget {
    Chat {
        session: Option<Uuid>,
    },
    Chats,
    Memories,
    Routines,
    Skills,
    Apps,
    Settings,
    Group {
        id: String,
    },
    /// The notifications pane, with alert `session` opened when there is one.
    Notice {
        session: Option<Uuid>,
    },
    /// A new chat that starts with `prompt`.
    Ask {
        prompt: String,
    },
    /// The Report a problem sheet, over the page on screen.
    Report,
}

/// The view the window goes to next. It is read once, so a reload does not
/// go back to it.
#[derive(Debug, Default)]
pub(crate) struct Pending(Mutex<Option<CenterTarget>>);

impl Pending {
    fn put(&self, target: CenterTarget) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(target);
    }

    fn take(&self) -> Option<CenterTarget> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// Opens the window on `target`. A window that is still loading reads it
/// with `center_pending`; one already open hears `center-open`.
pub(crate) fn open_on<R: Runtime>(
    app: &AppHandle<R>,
    pending: &Pending,
    target: CenterTarget,
) -> Result<(), CommandError> {
    pending.put(target.clone());
    open(app)?;
    // A window still loading reads `Pending` instead, so a lost event only
    // goes to the log.
    if let Err(e) = app.emit_to(LABEL, "center-open", &target) {
        log::warn!("telling the command center what to open: {e}");
    }

    Ok(())
}

#[tauri::command]
pub fn center_open(
    app: AppHandle,
    pending: State<'_, Pending>,
    target: CenterTarget,
) -> Result<(), CommandError> {
    open_on(&app, &pending, target)
}

/// The view the window was asked to show, once.
#[tauri::command]
pub fn center_pending(pending: State<'_, Pending>) -> Option<CenterTarget> {
    pending.take()
}

#[cfg(test)]
#[path = "../tests/center_targets.rs"]
mod tests;
