//! Signing this Mac in: through the website on a hosted server, or by choosing
//! the user's own server with its link code.

use crate::{
    bar::{self, app::open_url},
    error::{DesktopError, Result},
    thingy::{SERVER_ENABLED, Service, Thingy, identity::computer_name, state::LinkState},
    tray,
};
use std::{sync::Arc, time::SystemTime};
use tauri::{AppHandle, Manager};
use thingy_desktop_core::events::{CoreEvent, Events};
use thingy_proto::{
    ApiError, CompleteLogin, ListDevices, SecretText, StartLogin, link::LinkOffer, login_token,
};

/// Whether the server wants a sign-in rather than today's link flows.
#[tauri::command]
pub async fn login_hosted(thingy: Service<'_>) -> Result<bool> {
    Ok(thingy.has_login().await)
}

/// Opens the browser at the website with a new code for this key.
#[tauri::command]
pub async fn start_login(thingy: Service<'_>) -> Result<()> {
    let device = computer_name();
    let url = thingy.guest_call(StartLogin { device }).await?;
    open_url(url.expose().to_owned())
}

/// Finishes the sign-in with a token pasted from the website.
#[tauri::command]
pub async fn complete_login(app: AppHandle, thingy: Service<'_>, token: String) -> Result<()> {
    finish(&app, &thingy, token).await
}

/// Takes a `thingy://login` link: the same, then the bar shows how it went and
/// hears `login-failed` with why, if it did.
pub fn open_link(app: &AppHandle, url: &str) {
    if !SERVER_ENABLED {
        return;
    }

    let Some(token) = login_token(url) else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let thingy = app.state::<Arc<Thingy>>().inner().clone();
        let failed = finish(&app, &thingy, token).await.err();
        bar::show(&app, Some("link"));

        if let Some(failed) = failed {
            app.state::<Events>()
                .send(CoreEvent::LoginFailed(failed.to_string()));
        }
    });
}

async fn finish(app: &AppHandle, thingy: &Thingy, token: String) -> Result<()> {
    let token = SecretText::new(token.trim());
    thingy.guest_call(CompleteLogin { token }).await?;

    if thingy.link_state() != LinkState::Linked {
        // The key is on the account now; its events stream opens as it.
        thingy.restart_events();
        thingy.set_link_state(LinkState::Linked);
        tray::became_linked(app);
    }

    Ok(())
}

/// Chooses the server in a link code from `thingy-server link`. The app restarts
/// on it, signed in when the server took this key, else at its link screens.
#[tauri::command]
pub async fn use_own_server(app: AppHandle, thingy: Service<'_>, code: String) -> Result<()> {
    let offer = LinkOffer::parse(&code).map_err(|e| DesktopError::BadRequest(e.to_string()))?;
    let server = offer
        .server(SystemTime::now())
        .ok_or_else(|| DesktopError::BadRequest("that code expired or is not a server's".into()))?;
    let client = thingy.connect_to(server).await?;
    let link = match client.call(&ListDevices {}).await {
        Ok(_) => LinkState::Linked,
        Err(e)
            if matches!(
                e.downcast_ref::<ApiError>(),
                Some(ApiError::Unauthorized {})
            ) =>
        {
            LinkState::Unlinked
        }
        Err(e) => return Err(e.into()),
    };
    thingy.set_link_state(link);
    app.restart()
}
