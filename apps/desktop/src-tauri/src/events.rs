//! Passes the core's events on to the webviews, under the names and with
//! the payloads they listen for.

use serde_json::Value;
use tauri::{AppHandle, Emitter};
use thingy_desktop_core::events::CoreEvent;
use tokio::sync::broadcast::{Receiver, error::RecvError};

/// One event as the webviews hear it.
#[derive(Debug, PartialEq)]
struct Message {
    /// The window it goes to, or None for every window.
    window: Option<&'static str>,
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
        let _ = match message.window {
            Some(window) => app.emit_to(window, message.name, message.payload),
            None => app.emit(message.name, message.payload),
        };
    }
}

fn message(event: CoreEvent) -> Message {
    let (window, name, payload) = match event {
        CoreEvent::LinkState(state) => (None, "link-state", json(state)),
        CoreEvent::SignedOut(out) => (None, "signed-out", Value::Bool(out)),
        CoreEvent::AssistantConnected(moved) => (None, "assistant-connected", Value::Bool(moved)),
        CoreEvent::AssistantFailed(why) => (None, "assistant-failed", Value::String(why)),
        CoreEvent::LoginFailed(why) => (Some("bar"), "login-failed", Value::String(why)),
    };

    Message {
        window,
        name,
        payload,
    }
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
