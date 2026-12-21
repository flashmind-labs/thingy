//! The assistant's alerts: what it told the user on its own, such as a mail
//! digest or an arrival. They are notifications, not chats, until the user
//! replies in one. The lists leave them out, and the bell in the command
//! center's header lists them.

use super::{notify, route};
use crate::{error::Result, thingy::Service, thingy::Thingy, voice::Voice};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use thingy_desktop_core::notices::is_alert;
use thingy_proto::{DismissAlerts, Notice, ReadAlerts};
use uuid::Uuid;

pub use thingy_desktop_core::chat::alerts::AlertView;

/// Reads the alerts again and tells every window.
pub(crate) async fn refresh(app: &AppHandle) {
    app.state::<Arc<Thingy>>().refresh_alerts().await;
}

/// A chat notice that may be an alert. An alert shows as a macOS
/// notification, which opens it in the bell's pane, and as a row there;
/// nothing else opens by itself. Any other chat notice goes on as usual.
pub(super) async fn arrived(
    app: AppHandle,
    thingy: Arc<Thingy>,
    voice: Arc<Voice>,
    notice: Notice,
) {
    let alerts = match thingy.alerts().await {
        Ok(alerts) => alerts,
        Err(e) => {
            log::info!("reading the alerts: {e}");
            None
        }
    };
    let is_alert = is_alert(alerts.as_deref(), &notice);

    if alerts.is_some()
        && let Err(e) = app.emit("alerts", alerts)
    {
        log::warn!("telling the windows about the alerts: {e}");
    }

    route::chat_notice(&app, &thingy, &voice, notice, is_alert);
}

/// The alerts, newest first, or `None` when there are none to have.
#[tauri::command]
pub async fn alerts_list(thingy: Service<'_>) -> Result<Option<Vec<AlertView>>> {
    thingy.alerts().await
}

/// Marks alerts read, by `AlertView::session_id`.
#[tauri::command]
pub async fn alerts_read(app: AppHandle, thingy: Service<'_>, ids: Vec<Uuid>) -> Result<()> {
    for id in &ids {
        notify::dismiss_session(&app, &id.to_string());
    }

    thingy.call(ReadAlerts { ids }).await?;
    refresh(&app).await;
    Ok(())
}

/// Deletes alerts, by `AlertView::session_id`.
#[tauri::command]
pub async fn alerts_dismiss(app: AppHandle, thingy: Service<'_>, ids: Vec<Uuid>) -> Result<()> {
    for id in &ids {
        notify::dismiss_session(&app, &id.to_string());
    }

    thingy.call(DismissAlerts { ids }).await?;
    refresh(&app).await;
    Ok(())
}
