//! The overlay's and the main window's commands for the desktop link.

use super::{Desktop, hands, overlay::ScreenOverlay};
use crate::{
    error::{DesktopError, Result},
    thingy::Service,
};
use std::sync::Arc;
use tauri::{State, Wry};
use thingy_proto::desktop::Permission;

/// The screen's overlay, as a command takes it.
pub(crate) type Screen<'a> = State<'a, Arc<ScreenOverlay<Wry>>>;

/// Stop in the overlay: the assistant stops using the Mac.
#[tauri::command]
pub(crate) fn desktop_stop(desktop: State<'_, Arc<Desktop>>) {
    desktop.stop();
}

/// What the assistant is working on, for an overlay page that just loaded;
/// `None` when it is not at work.
#[tauri::command]
pub(crate) fn desktop_work(screen: Screen<'_>) -> Option<String> {
    screen.goal()
}

/// The permissions the assistant needed on this Mac and still does not
/// have, for the main window to ask for; none while it may not use the Mac.
#[tauri::command]
pub(crate) fn desktop_access(screen: Screen<'_>, thingy: Service<'_>) -> Vec<Permission> {
    if !thingy.use_mac() {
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
