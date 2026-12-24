//! Live voice in the Tauri app: the core's (`thingy_desktop_core::voice`),
//! with the avatar's window and the `Shell` its windows answer through.

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) mod avatar;
#[cfg(any(target_os = "android", target_os = "ios"))]
#[allow(dead_code)]
pub(crate) mod avatar {
    use crate::thingy::state::AvatarPoint;
    use serde::Serialize;
    use std::time::Duration;
    use tauri::{AppHandle, PhysicalPosition, Runtime, Window};
    pub use thingy_desktop_core::voice::avatar::{Avatar, Clicked, Corner, Notch};
    use thingy_desktop_core::voice::event::LiveEvent;

    pub const LABEL: &str = "avatar";
    pub(crate) const SHOWN_EVENT: &str = "avatar-shown";

    #[derive(Debug, Clone, Serialize)]
    pub struct AvatarState {
        pub native: bool,
        pub tucked: bool,
        pub bar: bool,
        pub docked: bool,
        pub notch: Option<Notch>,
        pub corner: Corner,
        pub goal: Option<String>,
        live: Option<LiveEvent>,
    }

    pub fn state<R: Runtime>(
        _app: &AppHandle<R>,
        goal: Option<String>,
        live: Option<LiveEvent>,
    ) -> AvatarState {
        AvatarState {
            native: false,
            tucked: false,
            bar: false,
            docked: false,
            notch: None,
            corner: Corner::default(),
            goal,
            live,
        }
    }

    pub fn start<R: Runtime>(_app: &AppHandle<R>) {}
    pub fn show<R: Runtime>(_app: &AppHandle<R>) -> tauri::Result<()> {
        Ok(())
    }
    pub fn rest<R: Runtime>(_app: &AppHandle<R>) {}
    pub fn dock<R: Runtime>(_app: &AppHandle<R>) -> tauri::Result<()> {
        Ok(())
    }
    pub fn undock<R: Runtime>(_app: &AppHandle<R>) {}
    pub(crate) fn is_docked<R: Runtime>(_app: &AppHandle<R>) -> bool {
        false
    }
    pub fn fit<R: Runtime>(
        _app: &AppHandle<R>,
        _width: f64,
        _height: f64,
        _tab: bool,
    ) -> tauri::Result<Corner> {
        Ok(Corner::default())
    }
    pub fn moved<R: Runtime>(_window: &Window<R>, _at: PhysicalPosition<i32>) {}
    pub fn throw_to<R: Runtime>(
        _app: &AppHandle<R>,
        _to: AvatarPoint,
        _last: bool,
    ) -> tauri::Result<bool> {
        Ok(false)
    }
    pub fn pressed<R: Runtime>(_app: &AppHandle<R>) -> tauri::Result<bool> {
        Ok(false)
    }
    pub fn released<R: Runtime>(_app: &AppHandle<R>) -> tauri::Result<Option<Clicked>> {
        Ok(None)
    }
    pub fn tuck<R: Runtime>(_app: &AppHandle<R>, _tucked: bool) {}
    pub fn bar_opened<R: Runtime>(
        _app: &AppHandle<R>,
        _bar_at: Option<PhysicalPosition<i32>>,
        _join_after: Duration,
    ) {
    }
    pub fn bar_hidden<R: Runtime>(_app: &AppHandle<R>) {}
    pub fn set_shown<R: Runtime>(_app: &AppHandle<R>, _shown: bool, _needed: bool) {}
    pub fn menu<R: Runtime>(_app: &AppHandle<R>) -> tauri::Result<()> {
        Ok(())
    }
}
mod shell;

pub(crate) use shell::AppShell;
pub(crate) use thingy_desktop_core::voice::{
    Answered, LIVE_ENABLED, NoticeCard, Voice, Waiting, audio, event, hotkey, news,
};
