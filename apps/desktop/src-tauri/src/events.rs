//! Passes the core's events on to the webviews, under the names and with
//! the payloads they listen for.

use crate::{bar, voice::avatar};
use serde_json::Value;
use tauri::{AppHandle, Emitter};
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
        let message = message(event);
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

fn message(event: CoreEvent) -> Message {
    let (to, name, payload) = match event {
        CoreEvent::LinkState(state) => (To::Every, "link-state", json(state)),
        CoreEvent::SignedOut(out) => (To::Every, "signed-out", Value::Bool(out)),
        CoreEvent::AssistantConnected(moved) => {
            (To::Every, "assistant-connected", Value::Bool(moved))
        }
        CoreEvent::AssistantFailed(why) => (To::Every, "assistant-failed", Value::String(why)),
        CoreEvent::LoginFailed(why) => {
            (To::Only(&[bar::LABEL]), "login-failed", Value::String(why))
        }
        CoreEvent::Live(live) => (To::Only(&[bar::LABEL, avatar::LABEL]), "live", json(live)),
        CoreEvent::NoticeCard(card) => (To::Only(&[avatar::LABEL]), "notice-card", json(card)),
    };

    Message { to, name, payload }
}

/// A payload as Tauri would have sent it.
fn json(payload: impl serde::Serialize) -> Value {
    serde_json::to_value(payload).unwrap_or_else(|e| {
        log::warn!("an event payload did not serialize: {e}");
        Value::Null
    })
}

#[cfg(test)]
#[path = "tests/events.rs"]
mod tests;
