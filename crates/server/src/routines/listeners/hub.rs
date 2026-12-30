//! Runs a session for each listener that should be open, as the saved settings say.

use super::{
    network::Network,
    session::{Session, Status},
};
use crate::{
    account::user::User, app::App, lock, routines::events::Topic, store::ListenerRow,
    vault::SecretName,
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use flashmind::core::CancellationToken;
use futures::future::join_all;
use rustls::pki_types::CertificateDer;
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    select,
    sync::{Notify, watch},
    task::JoinHandle,
    time::{MissedTickBehavior, interval, timeout},
};
use tokio_util::task::AbortOnDropHandle;
use uuid::Uuid;

/// How the listeners pace themselves.
#[derive(Debug, Clone)]
pub struct Settings {
    pub first_retry: Duration,
    pub max_retry: Duration,
    /// A connection that lasted this long starts the backoff over.
    pub healthy: Duration,
    /// How long a source may say nothing, not even that it is there.
    pub idle: Duration,
    /// How often the saved settings are read, besides when one changes.
    pub check_every: Duration,
    /// CAs trusted besides the public ones, for tests.
    pub extra_roots: Vec<CertificateDer<'static>>,
    /// Addresses to reach hosts at instead of looking them up, for tests.
    pub pins: Vec<(String, SocketAddr)>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            first_retry: Duration::from_secs(1),
            max_retry: Duration::from_secs(5 * 60),
            healthy: Duration::from_secs(60),
            idle: Duration::from_secs(5 * 60),
            check_every: Duration::from_secs(30),
            extra_roots: Vec::new(),
            pins: Vec::new(),
        }
    }
}

/// What a session was started with; when it is no longer so, another takes its place.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Revision {
    user: String,
    updated_at: DateTime<Utc>,
    /// The secrets it uses and when each last changed.
    secrets: Vec<(SecretName, Option<DateTime<Utc>>)>,
}

struct Running {
    revision: Revision,
    /// As its session last said.
    status: watch::Receiver<Status>,
    /// Dropping it closes the connection.
    task: AbortOnDropHandle<()>,
}

impl Running {
    /// Whether it still goes on, or waits for the user.
    fn stands(&self) -> bool {
        !self.task.is_finished() || matches!(*self.status.borrow(), Status::NeedsUser { .. })
    }
}

/// The open listeners, kept on [`App`].
#[derive(Default)]
pub struct Hub {
    running: Mutex<HashMap<Uuid, Running>>,
    /// How often [`Self::close`] ran, changed only while `running` is locked.
    closes: AtomicU64,
    changed: Notify,
    stop: CancellationToken,
    /// How connections are made, once [`start`] ran.
    reach: OnceLock<(Arc<Settings>, Network)>,
    supervisor: Mutex<Option<JoinHandle<()>>>,
}

impl Hub {
    /// How connections are made; `None` on a server that keeps none.
    pub(super) fn reach(&self) -> Option<&(Arc<Settings>, Network)> {
        self.reach.get()
    }

    /// Resolves once the server stops.
    pub(super) async fn stopped(&self) {
        self.stop.cancelled().await
    }

    /// Reads the saved settings again soon, after a change to a listener or a secret.
    pub fn refresh(&self) {
        self.changed.notify_one();
    }

    /// Closes listener `id` now, after it was changed or deleted. One that is still on opens again.
    pub(crate) fn close(&self, id: Uuid) {
        {
            let mut running = lock(&self.running);
            running.remove(&id);
            self.closes.fetch_add(1, Ordering::Relaxed);
        }
        self.refresh();
    }

    /// How listener `id` is doing; `None` when it is not open.
    pub fn status(&self, id: Uuid) -> Option<Status> {
        let running = lock(&self.running);
        let status = running.get(&id)?.status.borrow().clone();
        Some(status)
    }

    /// Closes every connection, waiting a while for what was heard to be stored.
    pub(crate) async fn stop(&self, drain: Duration) {
        self.stop.cancel();
        let supervisor = lock(&self.supervisor).take();

        if let Some(supervisor) = supervisor {
            let _ = supervisor.await;
        }

        let running: Vec<Running> = lock(&self.running).drain().map(|(_, one)| one).collect();
        let ended = join_all(running.into_iter().map(|running| running.task));

        if timeout(drain, ended).await.is_err() {
            log::warn!("listeners: some did not end in {drain:?}");
        }
    }
}

/// Opens the saved listeners and keeps them as their settings say. Only the first call counts.
pub fn start(app: &Arc<App>, settings: Settings) -> Result<()> {
    let network = Network::new(settings.extra_roots.clone(), settings.pins.clone())?;
    let settings = Arc::new(settings);
    let mut supervisor = lock(&app.listeners.supervisor);

    if supervisor.is_none() {
        let _ = app.listeners.reach.set((settings.clone(), network.clone()));
        *supervisor = Some(tokio::spawn(supervise(app.clone(), settings, network)));
    }

    Ok(())
}

async fn supervise(app: Arc<App>, settings: Arc<Settings>, network: Network) {
    let mut ticks = interval(settings.check_every);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        select! {
            _ = app.listeners.stop.cancelled() => return,
            _ = app.listeners.changed.notified() => {}
            _ = ticks.tick() => {}
        }

        if let Err(error) = check(&app, &settings, &network).await {
            log::warn!("listeners: unable to read the saved ones: {error:#}");
        }
    }
}

/// Closes the sessions that are no longer wanted as they are, and starts the missing ones.
async fn check(app: &Arc<App>, settings: &Arc<Settings>, network: &Network) -> Result<()> {
    let closes = app.listeners.closes.load(Ordering::Relaxed);
    let mut wanted = HashMap::new();

    for row in app.store.open_listeners().await? {
        let Some(user) = app.user(&row.user_id) else {
            continue;
        };

        if user.event_topics().await?.is_on(Topic::Listeners) {
            wanted.insert(row.id, (revision(&user, &row).await?, user, row));
        }
    }

    let hub = &app.listeners;
    let mut running = lock(&hub.running);

    // One was closed meanwhile, so what was read may be its old settings. `close` asks for
    // another check, which reads them again.
    if hub.closes.load(Ordering::Relaxed) != closes {
        return Ok(());
    }

    running.retain(|id, one| {
        one.stands()
            && wanted
                .get(id)
                .is_some_and(|(revision, ..)| *revision == one.revision)
    });

    for (id, (revision, user, row)) in wanted {
        if running.contains_key(&id) {
            continue;
        }

        let (said, status) = watch::channel(Status::Connecting);
        let session = Session {
            app: app.clone(),
            user,
            row,
            settings: settings.clone(),
            network: network.clone(),
            status: said,
            stop: hub.stop.clone(),
        };
        running.insert(
            id,
            Running {
                revision,
                status,
                task: AbortOnDropHandle::new(tokio::spawn(session.run())),
            },
        );
    }

    Ok(())
}

async fn revision(user: &User, row: &ListenerRow) -> Result<Revision> {
    let saved = user.saved_secrets().await?;
    let secrets = row
        .source
        .secrets()
        .into_iter()
        .map(|name| {
            let changed = saved
                .iter()
                .find(|secret| secret.name == name.as_ref())
                .map(|secret| secret.updated_at);
            (name.clone(), changed)
        })
        .collect();

    Ok(Revision {
        user: row.user_id.clone(),
        updated_at: row.updated_at,
        secrets,
    })
}
