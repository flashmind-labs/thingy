//! The command center: its window, its app menu, the view it opens on,
//! the views kept for the next launch and which chat it shows.

pub(crate) mod app_menu;
pub(crate) mod shown;
pub(crate) mod targets;
pub(crate) use thingy_desktop_core::center::view_cache;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) mod window;
#[cfg(any(target_os = "android", target_os = "ios"))]
#[allow(dead_code)]
pub(crate) mod window {
    use crate::error::{CommandError, Result};
    use tauri::{AppHandle, Runtime, Window, WindowEvent};

    pub const LABEL: &str = "center";

    #[derive(Default)]
    pub(crate) struct OnScreen;

    #[derive(Default)]
    pub(crate) struct FrameSave;

    #[derive(Default)]
    pub(crate) struct Widened;

    pub fn open<R: Runtime>(_app: &AppHandle<R>) -> Result<(), CommandError> {
        Ok(())
    }

    pub fn restore_workspace<R: Runtime>(_app: &AppHandle<R>) -> Result<(), CommandError> {
        Ok(())
    }

    pub(crate) fn next_label() -> String {
        LABEL.to_owned()
    }

    pub(crate) fn open_new<R: Runtime>(
        _app: &AppHandle<R>,
        _label: &str,
        _from: Option<&Window<R>>,
    ) -> Result<(), CommandError> {
        Ok(())
    }

    pub(crate) fn save_workspace_later<R: Runtime>(_app: &AppHandle<R>) {}

    pub(crate) fn hide_on_close<R: Runtime>(_window: &Window<R>) -> bool {
        false
    }

    pub(crate) fn save_main_frame<R: Runtime>(_app: &AppHandle<R>) {}

    pub(crate) fn is_center(label: &str) -> bool {
        label == LABEL
    }

    pub(crate) fn closed<R: Runtime>(_app: &AppHandle<R>, _label: &str) {}

    pub(crate) fn on_window_event<R: Runtime>(_window: &Window<R>, _event: &WindowEvent) {}

    pub(crate) fn forget<R: Runtime>(_app: &AppHandle<R>, _label: &str) {}

    #[tauri::command]
    pub fn center_close_window(_window: Window) -> Result<(), CommandError> {
        Ok(())
    }

    #[tauri::command]
    pub fn center_make_room(_width: f64, _animate: bool) -> Result<Option<f64>, CommandError> {
        Ok(None)
    }

    #[tauri::command]
    pub fn center_give_back_room(_animate: bool) -> Result<Option<f64>, CommandError> {
        Ok(None)
    }

    #[tauri::command]
    pub fn open_center(_app: AppHandle) -> Result<(), CommandError> {
        Ok(())
    }
}

pub(crate) use shown::{Seen, Shown, on_screen, remember_for};
pub(crate) use targets::{CenterTarget, CurrentTargets, Pending, open_on};
pub(crate) use window::{closed, hide_on_close, is_center, open, restore_workspace};
