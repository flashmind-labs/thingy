//! The tray icon and its menu, with the Recent chats.
//! Entry points: `install`, `refresh`, `became_linked`.

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod menu;

#[cfg(not(any(target_os = "windows", target_os = "android", target_os = "ios")))]
pub(crate) use menu::REPORT;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) use menu::{Recent, became_linked, install, refresh, refresh_recent};

#[cfg(any(target_os = "android", target_os = "ios"))]
#[derive(Default)]
pub(crate) struct Recent;

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn install(
    _app: &tauri::App,
    _thingy: &std::sync::Arc<crate::thingy::Thingy>,
) -> tauri::Result<()> {
    Ok(())
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn refresh(_app: &tauri::AppHandle) {}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn became_linked(_app: &tauri::AppHandle) {}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) async fn refresh_recent(_app: tauri::AppHandle) {}
