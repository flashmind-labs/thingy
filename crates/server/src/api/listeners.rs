//! The caller's event listeners in Settings, which only shows them: the assistant sets them up.

use super::Reply;
use crate::{
    account::user::User,
    api::router::{Cx, Sink},
    app::App,
    protocol::{
        ApiError, ListListeners, ListenerInfo, ListenerState, ListenerWatch, WatchListener,
    },
    routines::{
        events::Topic,
        listeners::{
            Source, Status, check,
            preview::{End, LONGEST, Preview},
            starts_for,
        },
    },
    store::ListenerRow,
};
use anyhow::Result;
use uuid::Uuid;

/// How much of a message a preview shows, which is enough for its fields.
const PREVIEW_CHARS: usize = 32 * 1024;

impl From<check::Refusal> for ApiError {
    fn from(refusal: check::Refusal) -> Self {
        match refusal {
            check::Refusal::Read(error) => error.into(),
            refusal => ApiError::bad_request(refusal.to_string()),
        }
    }
}

/// What decides whether the user's listeners may be open, besides their own switch.
struct Routines {
    topic_on: bool,
    on: Vec<Uuid>,
}

impl Routines {
    async fn of(user: &User) -> Result<Self> {
        let on = user.event_routines().await?;
        Ok(Self {
            topic_on: user.event_topics().await?.is_on(Topic::Listeners),
            on: on
                .iter()
                .filter(|routine| routine.topic == Topic::Listeners)
                .map(|routine| routine.job.id)
                .collect(),
        })
    }

    fn state(&self, app: &App, row: &ListenerRow) -> (ListenerState, Option<String>) {
        if !row.enabled {
            return (ListenerState::Off, None);
        }

        if !self.topic_on {
            let why = "events from listeners are turned off".to_owned();
            return (ListenerState::RoutineOff, Some(why));
        }

        if !self.on.contains(&row.routine_id) {
            let why = "its routine is off or deleted".to_owned();
            return (ListenerState::RoutineOff, Some(why));
        }

        match app.listeners.status(row.id) {
            None | Some(Status::Connecting) => (ListenerState::Connecting, None),
            Some(Status::Connected { .. }) => (ListenerState::Connected, None),
            Some(Status::Retrying { why, .. }) => (ListenerState::Retrying, Some(why)),
            Some(Status::NeedsUser { why }) => (ListenerState::NeedsUser, Some(why)),
        }
    }

    fn info(&self, app: &App, row: ListenerRow) -> Result<ListenerInfo> {
        let (state, why) = self.state(app, &row);
        Ok(ListenerInfo {
            id: row.id.to_string(),
            source: row.source.to_string(),
            starts_for: starts_for(&row.source, &row.rules),
            can_watch: !matches!(row.source, Source::Tractive(_)),
            name: row.name,
            routine_id: row.routine_id.to_string(),
            enabled: row.enabled,
            state,
            why,
            wakes_per_hour: u32::try_from(row.wakes_per_hour)?,
            wakes_used: u32::try_from(row.wakes_used)?,
            waiting: u32::try_from(row.waiting)?,
            last_event_at: row.last_event_at.map(|at| at.timestamp_millis()),
        })
    }
}

pub(super) async fn list_listeners(cx: Cx, _: ListListeners) -> Reply<Vec<ListenerInfo>> {
    let rows = cx.user.listeners().await?;
    let routines = Routines::of(&cx.user).await?;
    let infos: Result<Vec<_>> = rows
        .into_iter()
        .map(|row| routines.info(&cx.app, row))
        .collect();
    Ok(infos?)
}

/// Shows what a listener's source says as it comes, until the app stops reading.
pub(super) async fn watch_listener(
    cx: Cx,
    WatchListener { id }: WatchListener,
    sink: Sink<ListenerWatch>,
) -> Reply<()> {
    let rows = cx.user.listeners().await?;
    let row = rows
        .into_iter()
        .find(|row| row.id.to_string() == id)
        .ok_or(ApiError::NotFound {})?;
    check::preview(&cx.user, &row.source).await?;
    let end = tokio::select! {
        _ = sink.closed() => return Ok(()),
        end = show(&cx, &row.source, &sink) => end?,
    };
    sink.send(&ListenerWatch::Ended {
        why: end.to_string(),
    })
    .await?;
    Ok(())
}

async fn show(cx: &Cx, source: &Source, sink: &Sink<ListenerWatch>) -> Reply<End> {
    let opening = Preview::open(&cx.app, &cx.user, source, LONGEST, PREVIEW_CHARS);
    let mut preview = match opening.await {
        Ok(preview) => preview,
        Err(end) => return Ok(end),
    };
    sink.send(&ListenerWatch::Connected {}).await?;

    loop {
        match preview.next().await {
            Ok(text) => sink.send(&ListenerWatch::Message { text }).await?,
            Err(end) => return Ok(end),
        }
    }
}
