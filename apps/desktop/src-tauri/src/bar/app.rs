//! App-wide commands: link state, this Mac's settings, opening links and
//! the log, starting over and quitting.

use crate::{
    center::view_cache::ViewCache,
    desktop::{ACCESS_EVENT, DesktopLink},
    error::{DesktopError, Result},
    platform::logfile,
    thingy::{
        LinkView, SERVER_ENABLED, Service, identity, state::LinkState, state::NoticeVoice,
        state::PauseLength,
    },
    tray,
    voice::LIVE_ENABLED,
};
use serde::Serialize;
use std::{path::Path, sync::Arc};
use tauri::{AppHandle, Emitter, Manager, State};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri_plugin_autostart::ManagerExt;
#[cfg(any(target_os = "android", target_os = "ios"))]
use tauri_plugin_opener::OpenerExt;
use thingy_desktop_core::desktop::{background::Setting as Background, privacy::Shield};
use thingy_proto::{
    LiveEngine,
    desktop::{Access, Permission},
};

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
    /// The app has no server address yet: the window shows the connect screen.
    needs_address: bool,
    /// Show the assistant on screen: the avatar stays up.
    avatar: bool,
}

#[tauri::command]
pub fn status(thingy: Service<'_>) -> Status {
    Status {
        link: thingy.link_state(),
        session: thingy.session(),
        signed_out: SERVER_ENABLED && thingy.signed_out(),
        server: SERVER_ENABLED,
        live: SERVER_ENABLED && LIVE_ENABLED,
        needs_address: SERVER_ENABLED && thingy.address().is_none(),
        avatar: thingy.show_avatar(),
    }
}

#[tauri::command]
pub async fn link_offer(thingy: Service<'_>) -> Result<LinkView> {
    thingy.link_offer(&identity::computer_name()).await
}

#[tauri::command]
pub async fn unlink(app: AppHandle, thingy: Service<'_>) -> Result<()> {
    thingy.unlink().await?;
    // Only the open webviews listen; there is nothing to do if none does.
    let _ = app.emit("link-state", thingy.link_state());
    tray::refresh(&app);
    Ok(())
}

/// Forgets this computer's key and starts again with a new one, the only
/// way back after the phone removed it.
#[tauri::command]
pub fn start_over(
    app: AppHandle,
    thingy: Service<'_>,
    views: State<'_, Arc<ViewCache>>,
) -> Result<()> {
    thingy.chats().clear();
    views.clear();
    identity::forget(&app)?;
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    app.restart();
    #[cfg(any(target_os = "android", target_os = "ios"))]
    app.exit(0);
    #[cfg(any(target_os = "android", target_os = "ios"))]
    Ok(())
}

#[derive(Serialize)]
pub struct Settings {
    name: String,
    version: String,
    autostart: bool,
    notice_voice: NoticeVoice,
    /// In live mode a pause sends, rather than only "send".
    send_on_pause: bool,
    /// How long that pause is.
    pause_length: PauseLength,
    /// What hears and answers in live mode.
    live_engine: LiveEngine,
    /// Live mode reads replies aloud.
    speak_replies: bool,
    /// Live mode plays its short sounds.
    voice_sounds: bool,
    /// Whether this computer is a Mac the assistant could use.
    mac: bool,
    /// What the assistant may do on this Mac: run commands and use files,
    /// and see and control the screen.
    mac_access: Access,
    /// The privacy shield.
    privacy: Shield,
    /// Working in the background.
    background: Background,
    /// Show the assistant on screen.
    show_avatar: bool,
}

#[tauri::command]
pub fn settings(app: AppHandle, thingy: Service<'_>) -> Settings {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let autostart = false;
    Settings {
        name: identity::computer_name(),
        version: app.package_info().version.to_string(),
        autostart,
        notice_voice: thingy.notice_voice(),
        send_on_pause: thingy.send_on_pause(),
        pause_length: thingy.pause_length(),
        live_engine: thingy.live_engine(),
        speak_replies: thingy.speak_replies(),
        voice_sounds: thingy.voice_sounds(),
        mac: cfg!(target_os = "macos"),
        mac_access: thingy.mac_access(),
        privacy: thingy.privacy(),
        background: thingy.background(),
        show_avatar: thingy.show_avatar(),
    }
}

/// Saves the privacy shield: whether it is on and the apps it blocks.
#[tauri::command]
pub fn set_privacy(thingy: Service<'_>, shield: Shield) {
    thingy.set_privacy(shield);
}

/// Saves whether the assistant works in the background, and whether it may
/// bring an app forward when an action needs that.
#[tauri::command]
pub fn set_background(thingy: Service<'_>, background: Background) {
    thingy.set_background(background);
}

/// What the assistant may do on this Mac: either group dials the desktop
/// link at once, and with neither it closes, so the server has no Mac.
#[tauri::command]
pub fn set_mac_access(app: AppHandle, thingy: Service<'_>, access: Access) {
    thingy.set_mac_access(access);

    // Only a Mac has a link.
    if let Some(link) = app.try_state::<DesktopLink>() {
        link.set_access(access);
    }

    // Nothing is asked for while the assistant may not use the screen.
    if !access.screen {
        let none: [Permission; 0] = [];

        if let Err(e) = app.emit(ACCESS_EVENT, none) {
            log::debug!("clearing the permission prompt: {e}");
        }
    }
}

/// Voice notes: ask first, read aloud right away, or off.
#[tauri::command]
pub fn set_notice_voice(thingy: Service<'_>, choice: NoticeVoice) {
    thingy.set_notice_voice(choice);
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<()> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let manager = app.autolaunch();
        let result = if enabled {
            manager.enable()
        } else {
            manager.disable()
        };
        result.map_err(|e| DesktopError::Other(e.into()))
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (app, enabled);
        Ok(())
    }
}

/// The app has no menu bar of its own, so the bar handles ⌘Q.
#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}

/// Opens a link from a reply in the browser, never in the bar.
#[tauri::command]
pub fn open_url(app: AppHandle, url: String) -> Result<()> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = app;
        thingy_desktop_core::platform::open_url(&url)
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        app.opener()
            .open_url(&url, None::<&str>)
            .map_err(|e| DesktopError::Other(e.into()))
    }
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
