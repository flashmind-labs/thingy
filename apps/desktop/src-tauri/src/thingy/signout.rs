//! Signing out of the Thingy server and back in, from Settings. A Mac signed
//! out keeps its key and its link, makes no server calls and takes no
//! notices; signing in is the same account again.

use crate::{
    error::Result,
    palette::PaletteCache,
    thingy::{Service, Thingy, state::LinkState},
    tray,
    voice::Voice,
};
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use thingy_desktop_core::events::{CoreEvent, Events};
use thingy_proto::ListDevices;

/// Stops using the server: the assistant and voice go off.
#[tauri::command]
pub async fn sign_out(app: AppHandle, thingy: Service<'_>) -> Result<()> {
    thingy.sign_out().await;
    let voice = app.state::<Arc<Voice>>();

    if voice.is_live() {
        voice.leave_live();
    }

    app.state::<Arc<PaletteCache>>().link_changed();
    let events = app.state::<Events>();
    events.send(CoreEvent::SignedOut(true));
    events.send(CoreEvent::LinkState(thingy.link_state()));
    tray::refresh(&app);
    Ok(())
}

/// Connects again with the kept key. What the server has comes back through
/// the sync that follows the link, with no restart. A server that does not
/// answer leaves this Mac signed out, and says why.
#[tauri::command]
pub async fn sign_in(app: AppHandle, thingy: Service<'_>) -> Result<()> {
    resume(&app, &thingy).await
}

/// `sign_in`, for the flows that start an account on this Mac.
pub(super) async fn resume(app: &AppHandle, thingy: &Thingy) -> Result<()> {
    if !thingy.signed_out() {
        return Ok(());
    }

    thingy.set_signed_out(false);

    if let Err(e) = thingy.call(ListDevices {}).await {
        // A key the server dropped is not signed out, it is removed.
        if thingy.link_state() == LinkState::Revoked {
            app.state::<Events>()
                .send(CoreEvent::LinkState(LinkState::Revoked));
        } else {
            thingy.set_signed_out(true);
        }

        return Err(e);
    }

    app.state::<Events>().send(CoreEvent::SignedOut(false));
    app.state::<Arc<PaletteCache>>().link_changed();
    tray::became_linked(app);
    Ok(())
}
