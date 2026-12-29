//! The caller's event listeners in Settings.

use super::{Reply, found};
use crate::{
    account::user::User,
    api::router::Cx,
    app::App,
    protocol::{
        ApiError, CreateListener, DeleteListener, ListListeners, ListenerInfo, ListenerStarts,
        ListenerState, UpdateListener,
    },
    routines::{
        events::{EventTrigger, Topic},
        listeners::{Rules, Source, Status, check},
    },
    store::{ListenerRow, NewListener, UpdateListener as Change},
};
use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

impl From<check::Refusal> for ApiError {
    fn from(refusal: check::Refusal) -> Self {
        match refusal {
            check::Refusal::Read(error) => error.into(),
            refusal => ApiError::bad_request(refusal.to_string()),
        }
    }
}

/// Reads `from` as `T`. The app's types and the saved ones have the same JSON, and the saved ones
/// check what they are given.
fn same<T: DeserializeOwned>(from: &impl Serialize) -> Result<T, serde_json::Error> {
    serde_json::from_value(serde_json::to_value(from)?)
}

fn taken<T: DeserializeOwned>(from: &impl Serialize) -> Reply<T> {
    same(from).map_err(|error| ApiError::bad_request(error.to_string()))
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
            source: same(&row.source).context("a saved source the app cannot read")?,
            rules: same(&row.rules).context("saved rules the app cannot read")?,
            name: row.name,
            routine_id: row.routine_id.to_string(),
            enabled: row.enabled,
            state,
            why,
            last_event_at: row.last_event_at.map(|at| at.timestamp_millis()),
        })
    }
}

fn listener_id(id: &str) -> Reply<Uuid> {
    id.parse().map_err(|_| ApiError::NotFound {})
}

async fn row(cx: &Cx, id: Uuid) -> Reply<ListenerRow> {
    let rows = cx.user.listeners().await?;
    rows.into_iter()
        .find(|row| row.id == id)
        .ok_or(ApiError::NotFound {})
}

async fn info(cx: &Cx, id: Uuid) -> Reply<ListenerInfo> {
    let row = row(cx, id).await?;
    Ok(Routines::of(&cx.user).await?.info(&cx.app, row)?)
}

/// The routine to start. A new one is named after its listener.
async fn routine(cx: &Cx, starts: &ListenerStarts, name: &str) -> Reply<Uuid> {
    match starts {
        ListenerStarts::Routine { id } => {
            let id = id.parse().map_err(|_| check::Refusal::Routine)?;
            Ok(check::routine(&cx.user, id).await?.id)
        }
        ListenerStarts::Task { task } => {
            let schedule = EventTrigger(Topic::Listeners).to_string();
            let id = cx
                .user
                .create_cron(name, &schedule, task.trim())
                .await
                .map_err(|error| ApiError::bad_request(error.to_string()))?;
            Ok(id.parse().context("a routine's id")?)
        }
    }
}

/// Deletes the routine just made for a listener that could not be saved.
async fn undo_routine(cx: &Cx, starts: &ListenerStarts, id: Uuid) {
    if matches!(starts, ListenerStarts::Task { .. })
        && let Err(error) = cx.user.delete_cron(&id.to_string()).await
    {
        log::warn!("listeners: unable to delete an unused routine: {error:#}");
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

pub(super) async fn create_listener(cx: Cx, req: CreateListener) -> Reply<ListenerInfo> {
    let name = check::name(&req.name)?;
    let source: Source = taken(&req.source)?;
    let rules: Rules = taken(&req.rules)?;
    check::settings(&source, &rules)?;
    check::secrets(&cx.user, &source).await?;

    let routine_id = routine(&cx, &req.starts, name).await?;
    let new = NewListener {
        name,
        source: &source,
        rules: &rules,
        routine_id,
        enabled: false,
    };
    let id = match cx.user.create_listener(new).await {
        Ok(id) => id,
        Err(error) => {
            undo_routine(&cx, &req.starts, routine_id).await;
            return Err(error.into());
        }
    };
    cx.user.changed("");

    info(&cx, id).await
}

pub(super) async fn update_listener(cx: Cx, req: UpdateListener) -> Reply<ListenerInfo> {
    let id = listener_id(&req.id)?;
    let old = row(&cx, id).await?;
    let name = req.name.as_deref().map(check::name).transpose()?;
    let source: Option<Source> = req.source.as_ref().map(taken).transpose()?;
    let rules: Option<Rules> = req.rules.as_ref().map(taken).transpose()?;
    let next = source.as_ref().unwrap_or(&old.source);

    if source.is_some() || rules.is_some() {
        check::settings(next, rules.as_ref().unwrap_or(&old.rules))?;
    }

    if source.is_some() || req.enabled == Some(true) {
        check::secrets(&cx.user, next).await?;
    }

    let routine_id = match &req.starts {
        Some(starts) => Some(routine(&cx, starts, name.unwrap_or(&old.name)).await?),
        None => None,
    };
    let change = Change {
        name,
        source: source.as_ref(),
        rules: rules.as_ref(),
        routine_id,
        enabled: req.enabled,
    };
    let updated = cx.user.update_listener(id, change).await;

    if !matches!(updated, Ok(true))
        && let (Some(starts), Some(routine)) = (&req.starts, routine_id)
    {
        undo_routine(&cx, starts, routine).await;
    }

    found(updated?)?;
    // It opens again as it is now, if it is on.
    cx.app.listeners.close(id);
    cx.user.changed("");

    info(&cx, id).await
}

pub(super) async fn delete_listener(cx: Cx, DeleteListener { id }: DeleteListener) -> Reply<()> {
    let id = listener_id(&id)?;
    let deleted = cx.user.delete_listener(id).await?;

    if deleted {
        cx.app.listeners.close(id);
    }

    found(deleted)
}
