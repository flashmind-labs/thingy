//! Connecting this app to its assistant: the connect screen's commands and
//! the `thingy://assistant` link.

use crate::{
    center::{self, view_cache::ViewCache},
    error::{DesktopError, Result},
    palette::PaletteCache,
    thingy::{
        SERVER_ENABLED, Service, Thingy,
        address::{AddressSource, AssistantAddress, linked_code},
    },
    tray,
};
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use thingy_desktop_core::events::{CoreEvent, Events};
use thingy_proto::link::{SignIn, read_sign_in};

/// What starts an assistant's link.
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

#[tauri::command]
pub fn scan_assistant(value: String) -> Result<SignIn> {
    read_sign_in(&value).map_err(|message| DesktopError::BadRequest(message.into()))
}

/// Connects to the assistant at a pasted address, a bare endpoint id or a
/// `thingy://assistant` link, and saves it.
#[tauri::command]
pub async fn connect_assistant(
    app: AppHandle,
    thingy: Service<'_>,
    address: String,
    code: Option<String>,
) -> Result<()> {
    connect(&app, &thingy, &address, code.as_deref()).await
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
        // An invitation makes an account on someone's server, so opening its link only fills in
        // the connect screen.
        let invited = linked_code(&url).is_some();
        let failed = match invited {
            true => None,
            false => connect(&app, &thingy, &url, None).await.err(),
        };

        if let Err(e) = center::open(&app) {
            log::warn!("opening the window for the assistant's link: {e}");
        }

        if invited {
            app.state::<Events>().send(CoreEvent::AssistantInvited(url));
        }

        if let Some(failed) = failed {
            app.state::<Events>()
                .send(CoreEvent::AssistantFailed(failed.to_string()));
        }
    });
}

async fn connect(
    app: &AppHandle,
    thingy: &Thingy,
    address: &str,
    code: Option<&str>,
) -> Result<()> {
    let address = address
        .parse::<AssistantAddress>()
        .map_err(|e| DesktopError::BadRequest(e.to_string()))?;
    let moved = thingy.connect_assistant(address, code).await?;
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
