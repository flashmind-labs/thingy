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
use serde::Serialize;
use std::{env, sync::Arc};
use tauri::{AppHandle, Manager};
use thingy_desktop_core::{
    events::{CoreEvent, Events},
    local::LocalServer,
};
use url::Url;

/// The website that makes a person's assistant and shows its address.
const SITE_URL: &str = "https://thingy.flashmind.com";
/// Names another website, for testing.
const SITE_VARIABLE: &str = "THINGY_SITE_URL";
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

/// Opens the website in the browser, where the person creates an assistant
/// and gets its address.
#[tauri::command]
pub fn create_assistant() -> Result<()> {
    let site = env::var(SITE_VARIABLE)
        .ok()
        .filter(|site| !site.trim().is_empty());
    let url = site_url(site.as_deref().unwrap_or(SITE_URL))?;
    open_url(Into::<String>::into(url))
}

/// The website's page, checked to be a URL.
fn site_url(site: &str) -> Result<Url> {
    Url::parse(site.trim())
        .map_err(|e| DesktopError::BadRequest(format!("{SITE_VARIABLE} is not a URL: {e}")))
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
            app.state::<Events>()
                .send(CoreEvent::AssistantFailed(failed.to_string()));
        }
    });
}

async fn connect(app: &AppHandle, thingy: &Thingy, address: &str) -> Result<()> {
    let address = address
        .parse::<AssistantAddress>()
        .map_err(|e| DesktopError::BadRequest(e.to_string()))?;
    let moved = thingy.connect_assistant(address).await?;
    // A server of its own is no longer needed.
    app.state::<Arc<LocalServer>>().stop().await;
    connected(app, moved);
    Ok(())
}

/// Tells the windows the app talks to another assistant now, or the same
/// one again: `moved` when its chats are another server's.
pub(crate) fn connected(app: &AppHandle, moved: bool) {
    if moved {
        // What the lists kept is the other server's.
        app.state::<Arc<ViewCache>>().clear();
    }

    app.state::<Arc<PaletteCache>>().link_changed();
    let events = app.state::<Events>();
    events.send(CoreEvent::SignedOut(false));
    events.send(CoreEvent::AssistantConnected(moved));
    tray::became_linked(app);
}

#[cfg(test)]
#[path = "../tests/thingy_assistant.rs"]
mod tests;
