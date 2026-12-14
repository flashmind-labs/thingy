//! App-wide commands: link state, this Mac's settings, opening links and
//! the log, starting over and quitting.

use crate::{
    beep::{LinkView, SERVER_ENABLED, Service, identity, state::LinkState, state::NoticeVoice},
    center::view_cache::ViewCache,
    error::{DesktopError, Result},
    platform::logfile,
    tray,
    voice::LIVE_ENABLED,
};
use serde::Serialize;
use std::{path::Path, sync::Arc};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_autostart::ManagerExt;

#[derive(Serialize)]
pub struct Status {
    link: LinkState,
    session: Option<String>,
    /// Signed out of the server in Settings: `link` reads unlinked meanwhile.
    signed_out: bool,
    /// Whether the desktop talks to a server at all (`SERVER_ENABLED`). Off, the window shows
    /// nothing of one: no account, sign in, subscription or assistant.
    server: bool,
    /// Whether live mode can start: the server and `LIVE_ENABLED` are both on. Off, no hint or
    /// shortcut mentions live mode or the orb.
    live: bool,
}

#[tauri::command]
pub fn status(beep: Service<'_>) -> Status {
    Status {
        link: beep.link_state(),
        session: beep.session(),
        signed_out: SERVER_ENABLED && beep.signed_out(),
        server: SERVER_ENABLED,
        live: SERVER_ENABLED && LIVE_ENABLED,
    }
}

#[tauri::command]
pub async fn link_offer(beep: Service<'_>) -> Result<LinkView> {
    beep.link_offer(&identity::computer_name()).await
}

#[tauri::command]
pub async fn unlink(app: AppHandle, beep: Service<'_>) -> Result<()> {
    beep.unlink().await?;
    // Only the open webviews listen; there is nothing to do if none does.
    let _ = app.emit("link-state", beep.link_state());
    tray::refresh(&app);
    Ok(())
}

/// Forgets this computer's key and starts again with a new one, the only
/// way back after the phone removed it.
#[tauri::command]
pub fn start_over(
    app: AppHandle,
    beep: Service<'_>,
    views: State<'_, Arc<ViewCache>>,
) -> Result<()> {
    beep.chats().clear();
    views.clear();
    identity::forget(&app)?;
    app.restart()
}

#[derive(Serialize)]
pub struct Settings {
    name: String,
    version: String,
    autostart: bool,
    notice_voice: NoticeVoice,
    /// In live mode a pause sends, rather than only "send".
    send_on_pause: bool,
}

#[tauri::command]
pub fn settings(app: AppHandle, beep: Service<'_>) -> Settings {
    Settings {
        name: identity::computer_name(),
        version: app.package_info().version.to_string(),
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        notice_voice: beep.notice_voice(),
        send_on_pause: beep.send_on_pause(),
    }
}

/// Voice notes: ask first, read aloud right away, or off.
#[tauri::command]
pub fn set_notice_voice(beep: Service<'_>, choice: NoticeVoice) {
    beep.set_notice_voice(choice);
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<()> {
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    result.map_err(|e| DesktopError::Other(e.into()))
}

/// The app has no menu bar of its own, so the bar handles ⌘Q.
#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}

/// Opens a link from a reply in the browser, never in the bar.
#[tauri::command]
pub fn open_url(url: String) -> Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(DesktopError::BadRequest("only web links open".into()));
    }

    open(&url)
}

/// Shows the app's log folder in Finder, for the tray's Show log.
pub(crate) fn open_log() -> Result<()> {
    let dir = logfile::dir().ok_or_else(|| DesktopError::BadRequest("no home folder".into()))?;
    open(&dir)
}

/// Hands `target`, a file, folder or link, to macOS's `open`.
pub(crate) fn open(target: impl AsRef<Path>) -> Result<()> {
    crate::platform::open(target.as_ref())?;
    Ok(())
}
