//! The overlay's and the main window's commands for the desktop link.

use super::{Desktop, chrome::Readiness, hands, overlay::ScreenOverlay};
use crate::voice::audio;
use crate::{
    error::{DesktopError, Result},
    thingy::Service,
};
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, State, Wry};
use thingy_proto::desktop::{Permission, Permissions};

/// What the setup sheet checks off: the assistant's permissions, then those
/// the server never asks about: the microphone, which only voice needs, and
/// Full Disk Access, for files its commands use.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct MacAccess {
    #[serde(flatten)]
    pub(crate) permissions: Permissions,
    pub(crate) microphone: bool,
    pub(crate) full_disk: bool,
}

/// The screen's overlay, as a command takes it.
pub(crate) type Screen<'a> = State<'a, Arc<ScreenOverlay<Wry>>>;

/// Stop in the overlay: the assistant stops using the Mac.
#[tauri::command]
pub(crate) fn desktop_stop(desktop: State<'_, Arc<Desktop>>) {
    desktop.stop();
}

/// Continue in the overlay: a task paused for the user goes on.
#[tauri::command]
pub(crate) fn desktop_go_on(desktop: State<'_, Arc<Desktop>>) {
    desktop.go_on();
}

/// The user sent `text` in the chat while a reply runs: when it says to go
/// on, a paused task goes on. True when it did, so the chat sends nothing.
#[tauri::command]
pub(crate) fn desktop_go_on_said(desktop: State<'_, Arc<Desktop>>, text: String) -> bool {
    desktop.go_on_if_said(&text)
}

/// What the assistant is working on, for an overlay page that just loaded;
/// `None` when it is not at work.
#[tauri::command]
pub(crate) fn desktop_work(screen: Screen<'_>) -> Option<String> {
    screen.goal()
}

/// The permissions the assistant needed on this Mac and still does not
/// have, for the main window to ask for; none while it may not use the screen.
#[tauri::command]
pub(crate) fn desktop_access(screen: Screen<'_>, thingy: Service<'_>) -> Vec<Permission> {
    if !thingy.mac_screen() {
        return Vec::new();
    }

    screen.needed()
}

/// Opens the page of System Settings where `permission` is turned on.
#[tauri::command]
pub(crate) async fn desktop_open_settings(permission: Permission) -> Result<()> {
    tokio::task::spawn_blocking(move || hands::request(permission))
        .await
        .map_err(|e| DesktopError::Other(e.into()))
}

/// Which permissions the assistant needs on this Mac are granted now, for
/// the setup sheet's check marks.
#[tauri::command]
pub(crate) async fn desktop_permissions() -> Result<MacAccess> {
    tokio::task::spawn_blocking(|| MacAccess {
        permissions: hands::permissions(),
        microphone: audio::mic_allowed(),
        full_disk: hands::full_disk_allowed(),
    })
    .await
    .map_err(|e| DesktopError::Other(e.into()))
}

/// Allow on the sheet's Microphone step: macOS asks, or its page in System
/// Settings opens when it asked before.
#[tauri::command]
pub(crate) async fn desktop_allow_microphone() -> Result<()> {
    tokio::task::spawn_blocking(audio::allow_mic)
        .await
        .map_err(|e| DesktopError::Other(e.into()))
}

/// Allow on the sheet's Full Disk Access step: its page in System Settings
/// opens, as macOS has no prompt for it.
#[tauri::command]
pub(crate) async fn desktop_allow_full_disk() -> Result<()> {
    tokio::task::spawn_blocking(hands::allow_full_disk)
        .await
        .map_err(|e| DesktopError::Other(e.into()))
}

/// Where Chrome stands for the setup sheet's Chrome step. It sends Chrome an
/// Apple Event, so the first check makes macOS ask for Automation.
#[tauri::command]
pub(crate) async fn desktop_chrome() -> Result<Readiness> {
    #[cfg(target_os = "macos")]
    return tokio::task::spawn_blocking(|| super::chrome::readiness(&super::chrome::osascript))
        .await
        .map_err(|e| DesktopError::Other(e.into()));
    #[cfg(not(target_os = "macos"))]
    return Ok(Readiness::Failed);
}

/// Quits and opens Thingy again, which macOS wants before Screen Recording
/// takes effect.
#[tauri::command]
pub(crate) fn desktop_relaunch(app: AppHandle) {
    app.restart();
}
