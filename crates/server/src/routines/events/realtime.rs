//! Hands incoming Composio trigger payloads to the event pipeline.

use super::{AppEvent, normalize::TriggerMessage, submit};
use crate::app::App;
use serde_json::Value;

/// Hands one trigger payload to the pipeline, for the user it names.
pub async fn deliver(app: &App, payload: &Value) {
    let Ok(message) = TriggerMessage::try_from(payload) else {
        log::debug!("events: trigger payload in an unknown shape");
        return;
    };
    let Some(user) = app
        .users()
        .into_iter()
        .find(|user| user.external_id() == message.user)
    else {
        // The project's channel carries every server's users.
        log::debug!("events: trigger for a user this server does not have");
        return;
    };

    match AppEvent::try_from(&message) {
        Ok(event) => submit(app, user.id(), event).await,
        Err(_) => log::debug!(
            "events: trigger {} made no event; user={user}",
            message.slug
        ),
    }
}
