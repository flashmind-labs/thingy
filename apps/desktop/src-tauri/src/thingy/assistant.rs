//! Connecting this app to its assistant: the connect screen's commands and
//! the `thingy://assistant` link the website hands back.

use crate::{
    bar::app::open_url,
    center::{self, view_cache::ViewCache},
    error::{DesktopError, Result},
    palette::PaletteCache,
    thingy::{
        SERVER_ENABLED, Service, Thingy,
        address::{AddressSource, AssistantAddress},
    },
    tray,
};
use iroh::EndpointId;
use serde::Serialize;
use std::{env, sync::Arc};
use tauri::{AppHandle, Emitter, Manager};
use url::Url;

/// The website that makes a person's assistant for their app's key.
const SITE_URL: &str = "https://thingy.flashmind.com";
/// Names another website, for testing.
const SITE_VARIABLE: &str = "THINGY_SITE_URL";
/// The website reads the app's key from this part of the link.
const KEY_PARAMETER: &str = "key";
/// What starts the link the website hands back.
pub(crate) const LINK: &str = "thingy://assistant";

/// What the connect screen and Settings show of the assistant.
#[derive(Serialize)]
pub struct AssistantView {
    /// Where the assistant answers, None while the app has no address.
    address: Option<String>,
    /// Where the address came from: one the app was started with cannot be
    /// changed here.
    source: Option<AddressSource>,
    /// This app's public key, which its assistant is made for.
    key: String,
}

#[tauri::command]
pub fn assistant(thingy: Service<'_>) -> AssistantView {
    let choice = thingy.address();

    AssistantView {
        source: choice.as_ref().map(|choice| choice.source),
        address: choice.map(|choice| choice.address),
        key: thingy.id().to_string(),
    }
}

/// Opens the website in the browser, where this app's key gets an assistant.
#[tauri::command]
pub fn create_assistant(thingy: Service<'_>) -> Result<()> {
    let site = env::var(SITE_VARIABLE)
        .ok()
        .filter(|site| !site.trim().is_empty());
    let url = create_url(site.as_deref().unwrap_or(SITE_URL), thingy.id())?;
    open_url(Into::<String>::into(url))
}

/// The website's page for `key`: `<site>/?key=<key>`.
fn create_url(site: &str, key: EndpointId) -> Result<Url> {
    let mut url = Url::parse(site.trim())
        .map_err(|e| DesktopError::BadRequest(format!("{SITE_VARIABLE} is not a URL: {e}")))?;
    url.query_pairs_mut()
        .append_pair(KEY_PARAMETER, &key.to_string());
    Ok(url)
}

/// Connects to the assistant at a pasted address, a bare endpoint id or a
/// `thingy://assistant` link, and saves it.
#[tauri::command]
pub async fn connect_assistant(app: AppHandle, thingy: Service<'_>, address: String) -> Result<()> {
    connect(&app, &thingy, &address).await
}

/// Takes a `thingy://assistant?address=iroh:<endpoint id>` link: the same as
/// pasting the address. The window opens, and hears `assistant-failed` with
/// why if it did not connect.
pub fn open_link(app: &AppHandle, url: &str) {
    if !SERVER_ENABLED {
        return;
    }

    let (app, url) = (app.clone(), url.to_owned());
    tauri::async_runtime::spawn(async move {
        let thingy = app.state::<Arc<Thingy>>().inner().clone();
        let failed = connect(&app, &thingy, &url).await.err();

        if let Err(e) = center::open(&app) {
            log::warn!("opening the window for the assistant's link: {e}");
        }

        if let Some(failed) = failed {
            let _ = app.emit("assistant-failed", failed.to_string());
        }
    });
}

async fn connect(app: &AppHandle, thingy: &Thingy, address: &str) -> Result<()> {
    let address = address
        .parse::<AssistantAddress>()
        .map_err(|e| DesktopError::BadRequest(e.to_string()))?;
    let moved = thingy.connect_assistant(address).await?;

    if moved {
        // What the lists kept is the other server's.
        app.state::<Arc<ViewCache>>().clear();
    }

    app.state::<PaletteCache>().link_changed();
    // Only the open webviews listen; there is nothing to do if none does.
    let _ = app.emit("signed-out", false);
    let _ = app.emit("assistant-connected", moved);
    tray::became_linked(app);
    Ok(())
}

#[cfg(test)]
#[path = "../tests/thingy_assistant.rs"]
mod tests;
