//! Passes the core's events on to the webviews, under the names and with
//! the payloads they listen for.

use crate::{bar, meeting, palette::PaletteCache, voice::avatar};
use serde_json::Value;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use thingy_desktop_core::events::CoreEvent;
use tokio::sync::broadcast::{Receiver, error::RecvError};

/// The windows that hear an event.
#[derive(Debug, Clone, Copy, PartialEq)]
enum To {
    Every,
    Only(&'static [&'static str]),
}

/// One event as the webviews hear it.
#[derive(Debug, PartialEq)]
struct Message {
    to: To,
    name: &'static str,
    payload: Value,
}

/// Emits everything `events` hears until the bus closes.
pub(crate) async fn bridge(app: AppHandle, mut events: Receiver<CoreEvent>) {
    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(RecvError::Lagged(missed)) => {
                log::warn!("the windows missed {missed} events");
                continue;
            }
            Err(RecvError::Closed) => return,
        };
        let Some(message) = message(event) else {
            chats_synced(&app);
            continue;
        };
        // Only the open webviews listen; there is nothing to do if none does.
        match message.to {
            To::Every => {
                let _ = app.emit(message.name, message.payload);
            }
            To::Only(windows) => {
                for window in windows {
                    let _ = app.emit_to(*window, message.name, &message.payload);
                }
            }
        }
    }
}

/// The chats changed: the palette reads them again, and so does the tray's
/// Recent.
fn chats_synced(app: &AppHandle) {
    app.state::<Arc<PaletteCache>>().chats_changed();
    tauri::async_runtime::spawn(crate::tray::refresh_recent(app.clone()));
}

/// What the webviews hear of `event`; None for `ChatsSynced`, which only
/// the app itself acts on.
fn message(event: CoreEvent) -> Option<Message> {
    let (to, name, payload) = match event {
        CoreEvent::LinkState(state) => (To::Every, "link-state", json(state)),
        CoreEvent::SignedOut(out) => (To::Every, "signed-out", Value::Bool(out)),
        CoreEvent::AssistantConnected(moved) => {
            (To::Every, "assistant-connected", Value::Bool(moved))
        }
        CoreEvent::AssistantFailed(why) => (To::Every, "assistant-failed", Value::String(why)),
        CoreEvent::Meeting(view) => (To::Only(&[meeting::LABEL]), "meeting", json(view)),
        CoreEvent::AssistantInvited(link) => (To::Every, "assistant-invited", Value::String(link)),
        CoreEvent::Live(live) => (To::Only(&[bar::LABEL, avatar::LABEL]), "live", json(live)),
        CoreEvent::NoticeCard(card) => (To::Only(&[avatar::LABEL]), "notice-card", json(card)),
        CoreEvent::SessionsChanged(id) => (
            To::Every,
            "sessions-changed",
            Value::String(id.map(|id| id.to_string()).unwrap_or_default()),
        ),
        CoreEvent::ChatDetails(id) => (To::Every, "chat-details", Value::String(id.to_string())),
        CoreEvent::Alerts(alerts) => (To::Every, "alerts", json(alerts)),
        CoreEvent::PaletteChanged => (To::Every, "palette-changed", Value::Null),
        CoreEvent::ChatsSynced => return None,
        CoreEvent::SyncStatus(status) => (To::Every, "chat-sync-status", json(status)),
        CoreEvent::AppConnected(slug) => (
            To::Only(&[bar::LABEL]),
            "app-connected",
            Value::String(slug),
        ),
        CoreEvent::McpSignedIn(failed) => (To::Only(&[bar::LABEL]), "mcp-signed-in", json(failed)),
    };

    Some(Message { to, name, payload })
}

/// A payload as Tauri would have sent it.
fn json(payload: impl serde::Serialize) -> Value {
    serde_json::to_value(payload).unwrap_or_else(|e| {
        log::warn!("an event payload did not serialize: {e}");
        Value::Null
    })
}
