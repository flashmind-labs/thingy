//! "Run on this Mac": the connect screen's and Settings' commands for the
//! server the app runs here, starting it at launch in that mode and
//! stopping it on quit.

use crate::{
    error::{DesktopError, Result},
    thingy::{Service, Thingy, assistant},
};
use secrecy::SecretString;
use serde::Serialize;
use std::{sync::Arc, time::Duration};
use tauri::{AppHandle, Manager, State};
use thingy_desktop_core::{
    local::{LocalServer, LocalStatus, keychain},
    state::ServerMode,
};

/// How long quitting waits for the server and its database to stop.
const STOP_WAIT: Duration = Duration::from_secs(30);

/// What the connect screen and Settings show of the server on this Mac.
#[derive(Serialize)]
pub struct LocalView {
    /// Whether this build carries it.
    available: bool,
    mode: ServerMode,
    status: LocalStatus,
    /// Whether a model key is saved for it.
    has_key: bool,
}

#[tauri::command]
pub fn local_server(thingy: Service<'_>, local: State<'_, Arc<LocalServer>>) -> LocalView {
    LocalView {
        available: local.available(),
        mode: thingy.server_mode(),
        status: local.status(),
        has_key: local.available() && keychain::exists(),
    }
}

/// Saves `key` when one is given, then starts the server on this Mac and
/// uses it from now on.
#[tauri::command]
pub async fn run_on_this_mac(app: AppHandle, key: Option<String>) -> Result<()> {
    if let Some(key) = key
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
    {
        save_key(SecretString::from(key)).await?;
    }

    let key = saved_key()
        .await
        .ok_or_else(|| DesktopError::BadRequest("Add your OpenRouter key first.".into()))?;
    start(&app, &key).await
}

/// Saves another model key, and starts the server again on it when it runs here.
#[tauri::command]
pub async fn set_local_key(app: AppHandle, key: String) -> Result<()> {
    let key = key.trim();

    if key.is_empty() {
        return Err(DesktopError::BadRequest(
            "Paste your OpenRouter key.".into(),
        ));
    }

    let key = SecretString::from(key.to_owned());
    save_key(key.clone()).await?;

    if app.state::<Arc<Thingy>>().server_mode() == ServerMode::ThisMac {
        start(&app, &key).await?;
    }

    Ok(())
}

/// Starts the server on this Mac again, as Settings' Try again does.
#[tauri::command]
pub async fn restart_local_server(app: AppHandle) -> Result<()> {
    run_on_this_mac(app, None).await
}

/// Stops the server on this Mac and goes back to the saved server. With
/// none saved the window shows the connect screen.
#[tauri::command]
pub async fn use_remote_server(app: AppHandle) -> Result<()> {
    app.state::<Arc<LocalServer>>().stop().await;
    let thingy = app.state::<Arc<Thingy>>().inner().clone();
    let moved = thingy.use_remote()?;

    if thingy.address().is_some() {
        assistant::connected(&app, moved);
    }

    Ok(())
}

/// Starts the server at launch when the app runs it.
pub fn start_at_launch(app: &AppHandle) {
    let mode = app.state::<Arc<Thingy>>().server_mode();
    let local = app.state::<Arc<LocalServer>>().inner().clone();

    if mode != ServerMode::ThisMac || !local.available() {
        return;
    }

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(key) = saved_key().await else {
            local.needs_key();
            return;
        };

        if let Err(e) = start(&app, &key).await {
            log::warn!("the server on this Mac did not start at launch: {e}");
        }
    });
}

/// Stops the server and its database, for quitting.
pub fn stop_for_quit(app: &AppHandle) {
    let Some(local) = app.try_state::<Arc<LocalServer>>() else {
        return;
    };
    let local = local.inner().clone();

    tauri::async_runtime::block_on(async move {
        if tokio::time::timeout(STOP_WAIT, local.stop()).await.is_err() {
            log::warn!("the server on this Mac did not stop in time");
        }
    });
}

/// Starts the server with `key`, then talks to it as its owner.
async fn start(app: &AppHandle, key: &SecretString) -> Result<()> {
    let local = app.state::<Arc<LocalServer>>().inner().clone();
    let thingy = app.state::<Arc<Thingy>>().inner().clone();
    let moved = local
        .start(key, |address| async move {
            thingy
                .use_this_mac(&address)
                .await
                .map_err(anyhow::Error::from)
        })
        .await?;
    assistant::connected(app, moved);
    Ok(())
}

/// The saved model key; a Keychain that cannot be read counts as none. The
/// Keychain may ask the user first, so it is read off the async workers.
async fn saved_key() -> Option<SecretString> {
    let read = tauri::async_runtime::spawn_blocking(keychain::load).await;

    match read {
        Ok(Ok(key)) => key,
        Ok(Err(e)) => {
            log::warn!("{e:#}");
            None
        }
        Err(e) => {
            log::warn!("reading the model key: {e}");
            None
        }
    }
}

/// Saves the model key, off the async workers like `saved_key`.
async fn save_key(key: SecretString) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || keychain::save(&key))
        .await
        .map_err(|e| DesktopError::Other(anyhow::anyhow!("saving the model key: {e}")))??;
    Ok(())
}
