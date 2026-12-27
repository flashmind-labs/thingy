//! The bar: one borderless window that shows and hides in place, and the
//! commands its page and the orb's call. Only the user opens it.

pub(crate) mod app;
pub(crate) mod appearance;
pub(crate) mod live;
pub(crate) mod pasted_image;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) mod window;
#[cfg(any(target_os = "android", target_os = "ios"))]
#[allow(dead_code)]
pub(crate) mod window {
    use crate::{
        error::{CommandError, Result},
        thingy::Service,
    };
    use tauri::{AppHandle, Runtime};

    pub(crate) const LABEL: &str = "bar";

    pub fn toggle<R: Runtime>(_app: &AppHandle<R>) {}
    pub fn show<R: Runtime>(_app: &AppHandle<R>, _view: Option<&str>) {}
    pub fn show_for_avatar<R: Runtime>(_app: &AppHandle<R>) {}
    pub fn is_focused<R: Runtime>(_app: &AppHandle<R>) -> bool {
        false
    }
    pub fn is_open<R: Runtime>(_app: &AppHandle<R>) -> bool {
        false
    }
    pub fn is_panel<R: Runtime>(_app: &AppHandle<R>) -> bool {
        false
    }
    pub fn hide<R: Runtime>(_app: &AppHandle<R>) {}
    pub(crate) fn dismiss<R: Runtime>(_app: &AppHandle<R>) {}
    pub fn put_away<R: Runtime>(_app: &AppHandle<R>) {}

    #[tauri::command]
    pub fn resize_bar(
        _app: AppHandle,
        _thingy: Service<'_>,
        _height: f64,
        _room: f64,
    ) -> Result<(), CommandError> {
        Ok(())
    }

    #[tauri::command]
    pub fn redraw_bar_shadow(_app: AppHandle) {}

    #[tauri::command]
    pub fn hide_bar(_app: AppHandle) {}
}
pub(crate) mod zoom;

pub(crate) use window::toggle;
pub(crate) use window::{
    LABEL, dismiss, hide, is_focused, is_open, is_panel, put_away, show, show_for_avatar,
};
