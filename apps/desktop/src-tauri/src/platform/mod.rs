//! The desktop app: its log, login `PATH`, metrics and updates. The log,
//! the login `PATH`, the metrics and the resource sampling are the core's
//! (`platform`); this keeps their commands and what needs the windows.

pub(crate) mod energy;
mod open;
pub(crate) use open::{open, reveal};

pub(crate) mod logfile;
#[cfg(all(unix, not(any(target_os = "android", target_os = "ios"))))]
pub(crate) use thingy_desktop_core::platform::login_path;
pub(crate) mod metrics;
#[cfg(not(any(target_os = "macos", target_os = "android", target_os = "ios")))]
pub(crate) mod update;
#[cfg(target_os = "macos")]
#[path = "update_macos.rs"]
pub(crate) mod update;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) mod update {
    use tauri::AppHandle;

    #[derive(Default)]
    pub struct Updates;

    pub async fn follow(_app: AppHandle) {}
    pub fn install(_app: &AppHandle) {}
    pub fn relaunching(_app: &AppHandle) -> bool {
        false
    }
}
