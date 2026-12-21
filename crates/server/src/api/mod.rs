//! Request handlers, one function per request type.

mod feeds;
mod routes;
mod runs;
use feeds::{ack_notice, get_updates, health, stock_chart, suggest_prompts};
pub use routes::router;
use runs::{
    active_run, answer_approval, answer_choice, answer_secret, cancel_run, chat, device_result,
    drop_steer, get_events, get_run, list_active_runs, speak_notice, steer_run, stop_agent,
};

mod auth;
pub mod http;
pub mod peer;
pub mod router;

use crate::{api::router::Cx, protocol::*};
use chrono::{DateTime, Utc};
use chrono_tz::{Tz, UTC};
use flashmind::cron::{CronSchedule, JobSchedule};
use uuid::Uuid;

mod alerts;
mod credentials;
mod crons;
mod devices;
mod findings;
mod grants;
mod live;
mod location;
mod memories;
pub(crate) mod retired;
mod secrets;
mod sessions;
mod settings;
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

/// When `schedule` next fires, reading a cron expression in `tz_name`.
fn next_run(schedule: &JobSchedule, tz_name: &str) -> Option<DateTime<Utc>> {
    let expression = match schedule {
        JobSchedule::Once(at) => return Some(*at),
        JobSchedule::Cron(expression) => expression,
        JobSchedule::OnWake { .. } => return None,
    };
    let tz: Tz = tz_name.parse().unwrap_or(UTC);
    CronSchedule::parse(expression)
        .ok()?
        .next_after_in_tz(&Utc::now(), tz)
        .map(|t| t.with_timezone(&Utc))
}

#[cfg(test)]
#[path = "../tests/api.rs"]
mod tests;
