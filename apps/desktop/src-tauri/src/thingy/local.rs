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
    local::{
        LocalKeys, LocalServer, LocalStatus,
        keychain::{self, LocalKey},
    },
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
    /// The optional keys saved for it.
    saved_keys: Vec<LocalKey>,
}

#[tauri::command]
pub fn local_server(thingy: Service<'_>, local: State<'_, Arc<LocalServer>>) -> LocalView {
    LocalView {
        available: local.available(),
        mode: thingy.server_mode(),
        status: local.status(),
        has_key: local.available() && keychain::exists(LocalKey::Openrouter),
        saved_keys: if local.available() {
            LocalKey::optional()
                .filter(|key| keychain::exists(*key))
                .collect()
        } else {
            Vec::new()
        },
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
        save_key(LocalKey::Openrouter, Some(SecretString::from(key))).await?;
    }

    let keys = saved_keys(None)
        .await
        .ok_or_else(|| DesktopError::BadRequest("Add your OpenRouter key first.".into()))?;
    start(&app, &keys).await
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
    save_key(LocalKey::Openrouter, Some(key.clone())).await?;
    restart_if_here(&app, Some(key)).await
}

/// Saves an optional key, or removes it when `value` is blank, and starts
/// the server again with it when it runs here.
#[tauri::command]
pub async fn set_local_optional_key(app: AppHandle, key: LocalKey, value: String) -> Result<()> {
    if key == LocalKey::Openrouter {
        return Err(DesktopError::BadRequest(
            "The OpenRouter key is not optional.".into(),
        ));
    }

    let value = value.trim();
    let value = (!value.is_empty()).then(|| SecretString::from(value.to_owned()));
    save_key(key, value).await?;
    restart_if_here(&app, None).await
}

/// Starts the server here again on the saved keys, when the app runs it and
/// a model key is saved; `provider` is the model key just saved, used in
/// place of reading it back.
async fn restart_if_here(app: &AppHandle, provider: Option<SecretString>) -> Result<()> {
    if app.state::<Arc<Thingy>>().server_mode() != ServerMode::ThisMac {
        return Ok(());
    }

    match saved_keys(provider).await {
        Some(keys) => start(app, &keys).await,
        None => Ok(()),
    }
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
        let Some(keys) = saved_keys(None).await else {
            local.needs_key();
            return;
        };

        if let Err(e) = start(&app, &keys).await {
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

/// Starts the server with `keys`, then talks to it as its owner.
async fn start(app: &AppHandle, keys: &LocalKeys) -> Result<()> {
    let local = app.state::<Arc<LocalServer>>().inner().clone();
    let thingy = app.state::<Arc<Thingy>>().inner().clone();
    let moved = local
        .start(keys, |address| async move {
            thingy
                .use_this_mac(&address)
                .await
                .map_err(anyhow::Error::from)
        })
        .await?;
    assistant::connected(app, moved);
    Ok(())
}

/// The saved keys, with `provider` in place of the saved model key when
/// given; None without a model key. A Keychain that cannot be read counts as
/// no key. The Keychain may ask the user first, so it is read off the async
/// workers.
async fn saved_keys(provider: Option<SecretString>) -> Option<LocalKeys> {
    let read = tauri::async_runtime::spawn_blocking(move || {
        let provider = provider.or_else(|| load_key(LocalKey::Openrouter))?;
        Some(LocalKeys {
            provider,
            composio: load_key(LocalKey::Composio),
            firecrawl: load_key(LocalKey::Firecrawl),
            elevenlabs: load_key(LocalKey::Elevenlabs),
        })
    })
    .await;

    match read {
        Ok(keys) => keys,
        Err(e) => {
            log::warn!("reading the local server's keys: {e}");
            None
        }
    }
}

/// One saved key, None when there is none or it cannot be read.
fn load_key(key: LocalKey) -> Option<SecretString> {
    match keychain::load(key) {
        Ok(value) => value,
        Err(e) => {
            log::warn!("{e:#}");
            None
        }
    }
}

/// Saves a key, or removes it given None, off the async workers like
/// `saved_keys`.
async fn save_key(key: LocalKey, value: Option<SecretString>) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || match value {
        Some(value) => keychain::save(key, &value),
        None => keychain::delete(key),
    })
    .await
    .map_err(|e| DesktopError::Other(anyhow::anyhow!("saving the key: {e}")))??;
    Ok(())
}
