//! Handing a command center window a view to show: what the bar, the tray, a
//! notice, another window or startup restore asks it to open. Entry points:
//! `open_on`, `center_open_new_window`, `CurrentTargets`.

use super::window::{LABEL, is_center, next_label, open, open_new, save_workspace_later};
use crate::error::{CommandError, Result};
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};
use tauri::{AppHandle, Emitter, Manager, Runtime, State, Window};

pub(crate) use thingy_desktop_core::center::CenterTarget;

/// The view each command center window goes to next, keyed by window label.
/// Read once on load, so a reload does not go back to it.
#[derive(Debug, Default)]
pub(crate) struct Pending(Mutex<HashMap<String, CenterTarget>>);

impl Pending {
    fn map(&self) -> MutexGuard<'_, HashMap<String, CenterTarget>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn put(&self, label: &str, target: CenterTarget) {
        self.map().insert(label.to_owned(), target);
    }

    fn take(&self, label: &str) -> Option<CenterTarget> {
        self.map().remove(label)
    }

    pub(crate) fn clear(&self, label: &str) {
        self.map().remove(label);
    }
}

/// The last restorable view each command center window showed, keyed by window
/// label, so startup can restore every open window.
#[derive(Debug, Default)]
pub(crate) struct CurrentTargets(Mutex<HashMap<String, CenterTarget>>);

impl CurrentTargets {
    fn map(&self) -> MutexGuard<'_, HashMap<String, CenterTarget>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set(&self, label: &str, target: Option<CenterTarget>) {
        match target {
            Some(target) => {
                if let Some(restorable) = target.restorable() {
                    self.map().insert(label.to_owned(), restorable);
                }
            }
            None => {
                self.map().remove(label);
            }
        }
    }

    pub(crate) fn get(&self, label: &str) -> Option<CenterTarget> {
        self.map().get(label).cloned()
    }

    pub(crate) fn clear(&self, label: &str) {
        self.map().remove(label);
    }
}

/// Opens the main window on `target`. A window that is still loading reads it
/// with `center_pending`; one already open hears `center-open`.
pub(crate) fn open_on<R: Runtime>(
    app: &AppHandle<R>,
    pending: &Pending,
    target: CenterTarget,
) -> Result<(), CommandError> {
    pending.put(LABEL, target.clone());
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

/// Opens a new command center window on `target` (or a new chat when `None`).
#[tauri::command]
pub fn center_open_new_window(
    app: AppHandle,
    window: Window,
    pending: State<'_, Pending>,
    targets: State<'_, CurrentTargets>,
    target: Option<CenterTarget>,
) -> Result<(), CommandError> {
    let target = target.unwrap_or_else(CenterTarget::new_chat);
    let label = next_label();
    targets.set(&label, Some(target.clone()));
    pending.put(&label, target);

    if let Err(e) = open_new(&app, &label, Some(&window)) {
        pending.clear(&label);
        targets.clear(&label);
        return Err(e);
    }

    save_workspace_later(&app);
    Ok(())
}

/// Records the view this command center window is currently showing, so the
/// next launch can restore it.
#[tauri::command]
pub fn center_set_target(
    window: Window,
    targets: State<'_, CurrentTargets>,
    target: Option<CenterTarget>,
) {
    if !is_center(window.label()) {
        return;
    }

    targets.set(window.label(), target);
    save_workspace_later(window.app_handle());
}

/// The view this window was asked to show, once.
#[tauri::command]
pub fn center_pending(window: Window, pending: State<'_, Pending>) -> Option<CenterTarget> {
    pending.take(window.label())
}
