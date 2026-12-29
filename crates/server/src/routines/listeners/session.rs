//! One listener's connection, opened again whenever it ends, and what becomes of its messages.

use super::{
    Settings,
    adapter::{self, Adapter, Dial, Failure},
    network::Network,
    rules,
};
use crate::{
    account::user::User,
    app::{App, Reach, UserNotice},
    lock,
    protocol::Notice,
    routines::events::{Accepted, AppEvent, DedupeKey, EventApp, EventKind, Source, accept},
    store::ListenerRow,
};
use chrono::{DateTime, Utc};
use flashmind::core::CancellationToken;
use futures::StreamExt;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{select, sync::mpsc, time::sleep};

/// Messages waiting for the rules and the database. A full queue stops the reading, which slows
/// the source down; none is dropped.
const QUEUE: usize = 64;
/// Tries to store an event before it is given up.
const STORE_TRIES: u32 = 5;

/// How a listener that is on is doing.
#[derive(Debug, Clone, PartialEq, Eq, strum::Display)]
pub enum Status {
    #[strum(to_string = "connecting")]
    Connecting,
    #[strum(to_string = "connected since {since}")]
    Connected { since: DateTime<Utc> },
    #[strum(to_string = "reconnecting at {at}: {why}")]
    Retrying { at: DateTime<Utc>, why: String },
    /// Stopped until its settings or its secrets change.
    #[strum(to_string = "stopped, it needs the user: {why}")]
    NeedsUser { why: String },
}

pub(super) struct Session {
    pub(super) app: Arc<App>,
    pub(super) user: Arc<User>,
    pub(super) row: ListenerRow,
    pub(super) settings: Arc<Settings>,
    pub(super) network: Network,
    pub(super) status: Arc<Mutex<Status>>,
    pub(super) stop: CancellationToken,
}

impl Session {
    /// Keeps the connection open until told to stop, or until only the user can go on.
    pub(super) async fn run(mut self) {
        let id = self.row.id;
        let mut adapter = adapter::of(&self.row.source);
        let mut failures = 0;

        loop {
            self.set(Status::Connecting);
            let started = Instant::now();
            let Some(failure) = self.connect(adapter.as_mut()).await else {
                log::info!("listeners: closed; id={id}");
                return;
            };

            if failure.needs_user() {
                log::warn!("listeners: stopped, {failure}; id={id}");
                self.set(Status::NeedsUser {
                    why: failure.to_string(),
                });
                self.tell_stopped(&failure);
                return;
            }

            if started.elapsed() >= self.settings.healthy {
                failures = 0;
            }

            let wait = self
                .settings
                .backoff(failures)
                .max(failure.retry_after().unwrap_or_default());
            failures += 1;
            log::info!("listeners: {failure}, connecting again in {wait:?}; id={id}");
            self.set(Status::Retrying {
                at: Utc::now() + wait,
                why: failure.to_string(),
            });

            select! {
                _ = self.stop.cancelled() => return,
                _ = sleep(wait) => {}
            }
        }
    }

    /// Tells the user that only they can get it going again.
    fn tell_stopped(&self, failure: &Failure) {
        let notice = UserNotice {
            user: self.user.id().to_owned(),
            notice: Notice {
                title: format!("{} stopped listening", self.row.name),
                body: format!("Thingy closed it: {failure}. Fix it in Settings > Listeners."),
                session_id: String::new(),
                app: None,
                approval: None,
                changed: false,
                group: false,
                waiting: false,
            },
            desktop: None,
            to: Reach::Everyone,
        };
        // Nobody listening just means no device is online; Settings still shows it.
        let _ = self.user.notifications.send(notice);
    }

    fn set(&self, status: Status) {
        *lock(&self.status) = status;
    }

    /// One connection, to its end; `None` when told to stop, once what it heard is stored.
    async fn connect(&mut self, adapter: &mut dyn Adapter) -> Option<Failure> {
        let stop = self.stop.clone();

        if self.row.source.check().is_err() {
            return Some(Failure::Settings);
        }

        let secrets = match self.user.open_secrets(&self.app.credential_key).await {
            Ok(secrets) => secrets,
            Err(error) => {
                log::warn!("listeners: unable to read secrets: {error:#}");
                return Some(Failure::Storage);
            }
        };
        let network = self.network.clone();
        let mut dial = Dial::new(&network, self.settings.idle, secrets);
        let opened = select! {
            _ = stop.cancelled() => return None,
            opened = adapter.open(&mut dial) => opened,
        };
        let mut messages = match opened {
            Ok(messages) => messages,
            Err(failure) => return Some(failure),
        };
        let used = dial.into_used();
        log::info!("listeners: connected; id={}", self.row.id);
        self.set(Status::Connected { since: Utc::now() });

        // Reading goes on while a message is stored, so a slow database is no silent source.
        let (queue, mut queued) = mpsc::channel(QUEUE);
        let read = async move {
            loop {
                let message = select! {
                    _ = stop.cancelled() => return None,
                    message = messages.next() => match message {
                        Some(Ok(message)) => message,
                        Some(Err(failure)) => return Some(failure),
                        None => return Some(Failure::Closed),
                    },
                };

                select! {
                    _ = stop.cancelled() => return None,
                    _ = queue.send(message) => {}
                }
            }
        };
        let store = async {
            while let Some(message) = queued.recv().await {
                self.take(adapter::scrub(message, &used)).await;
            }
        };
        let (ended, ()) = tokio::join!(read, store);
        ended
    }

    /// Passes `message` on when the rules make it an event.
    async fn take(&mut self, message: String) {
        // Postgres keeps no NUL.
        let message = message.replace("\\u0000", "");
        let message = serde_json::from_str(&message).unwrap_or(Value::String(message));
        let mut seen = self.row.seen.clone();
        let picked = rules::pick(&self.row.source, &self.row.rules, &message, &mut seen);
        let heard = match &picked {
            Some(picked) => match self.store(picked).await {
                Some(accepted) => matches!(accepted, Accepted::Stored(_)),
                // What it saw is not kept, so the next message tells the change again.
                None => return,
            },
            None => false,
        };

        if !heard && seen == self.row.seen {
            return;
        }

        // After the event is stored: a stop between the two repeats it with the same key.
        if let Err(error) = self
            .app
            .store
            .save_listener_seen(&self.row, &seen, heard)
            .await
        {
            log::warn!(
                "listeners: unable to save what was seen: {error:#}; id={}",
                self.row.id
            );
        }

        self.row.seen = seen;
    }

    /// Hands `picked` to the events pipeline; `None` when it could not be stored.
    async fn store(&self, picked: &rules::Picked) -> Option<Accepted> {
        let id = self.row.id;
        let event = AppEvent {
            app: EventApp::Listener,
            kind: EventKind::Listener,
            key: DedupeKey::new(&["listener", &id.to_string(), &picked.key]),
            summary: format!("{}: {}", self.row.name, picked.summary),
            detail: picked.detail(),
            ids: json!({"listener_id": id, "routine_id": self.row.routine_id}),
            raw: picked.data.clone(),
            source: Source::Listener,
            occurred: Utc::now(),
        };

        for attempt in 0..STORE_TRIES {
            match accept(&self.app, &self.user, event.clone()).await {
                Ok(accepted) => return Some(accepted),
                Err(error) => {
                    log::warn!("listeners: unable to store an event: {error:#}; id={id}");
                }
            }

            select! {
                _ = self.stop.cancelled() => return None,
                _ = sleep(self.settings.backoff(attempt)) => {}
            }
        }

        log::warn!("listeners: an event was lost; id={id}");
        None
    }
}

impl Settings {
    /// The wait after `failures` failures in a row: doubling, and random by half so listeners do
    /// not all come back at once.
    fn backoff(&self, failures: u32) -> Duration {
        let full = self
            .first_retry
            .saturating_mul(2_u32.saturating_pow(failures))
            .min(self.max_retry);
        full / 2 + (full / 2).mul_f64(rand::random())
    }
}
