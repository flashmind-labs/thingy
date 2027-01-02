//! Request handlers, one function per request type.

mod feeds;
mod routes;
mod runs;
use feeds::{
    ack_notice, distance_to, find_picture, get_updates, health, stock_chart, suggest_prompts,
};
pub use routes::router;
use runs::{
    active_run, answer_approval, answer_choice, answer_secret, cancel_image_edit, cancel_run, chat,
    chat_live, device_result, drop_steer, drop_steer_with, edit_image, get_events, get_run,
    list_active_runs, speak_notice, steer_run, steer_run_with, stop_agent,
};

mod auth;
pub mod http;
pub mod peer;
pub mod router;
mod share_page;
pub mod web;
mod ws;

use crate::{api::router::Cx, protocol::*, routines::cron::next_run};
use uuid::Uuid;

mod alerts;
mod bots;
mod browser;
mod cloudflare;
mod credentials;
mod crons;
mod dashboards;
mod devices;
mod grants;
mod listeners;
mod live;
mod location;
mod meetings;
mod memories;
mod people;
mod profile;
pub(crate) mod retired;
mod secrets;
mod sessions;
mod settings;
mod shares;
mod transcribe;
mod updates;
pub(crate) mod webhooks;

type Reply<T> = Result<T, ApiError>;

/// A chat id from a request; one that is not a UUID names no chat.
fn chat_id(id: &str) -> Reply<Uuid> {
    Uuid::parse_str(id).map_err(|_| ApiError::NotFound {})
}

/// The run, if it belongs to the caller.
async fn owned_run(cx: &Cx, id: &str) -> Reply<Run> {
    cx.user.run(id).await?.ok_or(ApiError::NotFound {})
}

fn found(found: bool) -> Reply<()> {
    if found {
        Ok(())
    } else {
        Err(ApiError::NotFound {})
    }
}

#[cfg(test)]
#[path = "../tests/api.rs"]
mod tests;
