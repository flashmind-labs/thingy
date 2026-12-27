//! The assistant's alerts: what it told the user on its own, such as a mail
//! digest or an arrival. They are notifications, not chats, until the user
//! replies in one. The lists leave them out, and the bell in the command
//! center's header lists them.

use super::notify;
use crate::{error::Result, thingy::Service, thingy::Thingy};
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use thingy_proto::{DismissAlerts, ReadAlerts};
use uuid::Uuid;

pub use thingy_desktop_core::chat::alerts::AlertView;

/// Reads the alerts again and tells every window.
pub(crate) async fn refresh(app: &AppHandle) {
    app.state::<Arc<Thingy>>().refresh_alerts().await;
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
