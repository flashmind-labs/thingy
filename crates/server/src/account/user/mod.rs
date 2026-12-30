//! One user and everything the server keeps for them, scoped so callers never pass a user id.
//! Only this module makes a `UserKey`, so no code outside a `User` can reach a user's rows.

mod apps;
mod bots;
mod credentials;
mod dashboards;
mod documents;
mod events;
mod feed_sync;
mod firecrawl;
mod keys;
mod learned;
mod listeners;
mod machines;
mod mcp;
mod mcp_config;
mod memories;
mod onepassword;
mod places;
mod profile;
mod rayfish;
mod routines;
mod runs;
mod sessions;
mod shares;
mod starters;
mod tailscale;

use crate::{
    agent::{decision::DecisionTool, metering::for_job},
    app::{App, TurnKind, UserNotice},
    apps::feeds::{self, SYNC_SWEEP},
    apps::{
        Composio,
        mcp::{FIRST_TOOLS_REFRESH, KEEP_ALIVE, McpSlot, TOOLS_REFRESH_SWEEP},
    },
    apps::{
        custom_mcp::Networks,
        rayfish::{Install as RayfishInstall, Rayfish},
        tailscale::{Install as TailscaleInstall, Tailscale},
    },
    cached::Cached,
    memory::memories::{
        CURATE_SWEEP, FILE_SWEEP, LOG_IDLE, LOG_MERGE_PAUSED, LOG_MERGE_SWEEP, LOG_SWEPT,
    },
    memory::starters::Cached as CachedStarters,
    memory::starters::background_paused,
    protocol::SharedUse,
    store::{Account, Feed, Store},
    tools::{search::SearchTool, server_shell},
};
use chrono::{NaiveDate, Utc};
use chrono_tz::Tz;
use flashmind::{core::CancellationToken, tools::mcp::McpRegistry};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    sync::{Arc, Mutex, PoisonError, RwLock, Weak},
};
use tokio::{
    sync::{Notify, OnceCell, broadcast},
    time::{Instant as TokioInstant, Interval, MissedTickBehavior, interval, interval_at},
};

pub use apps::AppTools;
pub use events::Topics;
pub use mcp::ServerTools;
pub(crate) use memories::{Merge, Merged, Recall};

/// Proof that a store call is made for one user. Only `User` makes one.
#[derive(Clone)]
pub struct UserKey(String);

impl AsRef<str> for UserKey {
    /// The user id the key was made for.
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl UserKey {
    /// A key for `id`, so store tests can call per-user methods.
    #[cfg(test)]
    pub(crate) fn for_test(id: &str) -> Self {
        Self(id.to_owned())
    }
}

pub struct User {
    id: String,
    /// The id Composio and the sandbox know the user by.
    external_id: String,
    key: UserKey,
    store: Store,
    /// This user, for parts that must reach back without keeping it alive.
    pub(crate) me: Weak<User>,
    pub(crate) composio_callback_url: Option<String>,
    credential_key: Arc<crate::account::credentials::CredentialKey>,
    /// Composio on the user's own key, read from `user_integrations` on first use; `None` when
    /// they saved none.
    user_composio: Cached<Option<Arc<Composio>>>,
    /// The same for search on their own Firecrawl key.
    user_firecrawl: Cached<Option<Arc<SearchTool>>>,
    /// What the user's 1Password Service Account token lists.
    user_onepassword: Cached<Arc<onepassword::Listing>>,
    /// Files memories under a category; without it they stay unfiled.
    decision: Arc<RwLock<Option<Arc<DecisionTool>>>>,
    /// MCP servers the user connected, such as Fastmail, made on first use.
    pub(crate) mcp: Arc<McpSlot>,
    /// The servers the user added by URL, which connect only when called.
    pub(crate) custom_mcp: OnceCell<McpRegistry>,
    /// Added servers reached without the registry: other sign-ins and stdio.
    pub(crate) direct_mcp: Arc<crate::apps::custom_mcp::Direct>,
    /// The users' linked Macs, where stdio servers the user runs there start.
    pub(crate) desktops: Arc<crate::app::desktop::Desktops>,
    /// The user's private networks, which reach the added servers on them.
    pub(crate) networks: Networks,
    /// Where servers its agents wrote run, when this server can.
    pub(crate) hosting: Option<crate::apps::custom_mcp::hosted::Hosting>,
    /// The secrets proxy, for servers that use the user's secrets.
    vault: Arc<crate::app::VaultProxy>,
    /// Sign-ins to added servers under way, by their OAuth `state`.
    pub(crate) mcp_flows: Mutex<HashMap<String, mcp::Flow>>,
    pub(crate) notifications: broadcast::Sender<UserNotice>,
    /// Suggested prompts, kept for 24 hours or until one is sent.
    pub(crate) starters: Mutex<Option<CachedStarters>>,
    /// Feeds being synced, so two syncs never read the same feed at once.
    syncing: Mutex<HashSet<Feed>>,
    improvement_ready: Notify,
    index_queue: Mutex<memories::IndexQueue>,
    improvement_batch: Mutex<Option<(uuid::Uuid, Weak<crate::memory::memories::graph::Batch>)>>,
    profile_queue: Mutex<Vec<String>>,
    profile_ready: Notify,
    /// Ends the background loops `start` began, once the account is gone.
    stopped: CancellationToken,
}

/// What every user is built from.
pub(crate) struct Shared {
    pub store: Store,
    pub notifications: broadcast::Sender<UserNotice>,
    pub composio_callback_url: Option<String>,
    pub credential_key: Arc<crate::account::credentials::CredentialKey>,
    pub decision: Arc<RwLock<Option<Arc<DecisionTool>>>>,
    pub desktops: Arc<crate::app::desktop::Desktops>,
    /// Where Rayfish is on this server, when it has it.
    pub rayfish: Option<RayfishInstall>,
    /// Where Tailscale is, likewise.
    pub tailscale: Option<TailscaleInstall>,
    /// Where servers agents wrote run, when this server can.
    pub hosting: Option<crate::apps::custom_mcp::hosted::Hosting>,
    pub vault: Arc<crate::app::VaultProxy>,
}

impl User {
    /// Builds the user `id` from the parts every user shares.
    pub(crate) fn new(account: &Account, shared: &Shared) -> Arc<Self> {
        // Only the admin's programs run on the server's machine.
        let admin = !shared.store.access().is_member(&account.id);

        Arc::new_cyclic(|me| Self {
            id: account.id.clone(),
            external_id: account.external_id.clone(),
            key: UserKey(account.id.clone()),
            store: shared.store.clone(),
            me: me.clone(),
            composio_callback_url: shared.composio_callback_url.clone(),
            credential_key: shared.credential_key.clone(),
            user_composio: Cached::default(),
            user_firecrawl: Cached::default(),
            user_onepassword: Cached::default(),
            decision: shared.decision.clone(),
            mcp: Arc::default(),
            custom_mcp: OnceCell::new(),
            direct_mcp: Arc::new(crate::apps::custom_mcp::Direct::new(
                crate::apps::custom_mcp::SecretOwner {
                    store: shared.store.clone(),
                    user: UserKey(account.id.clone()),
                    key: shared.credential_key.clone(),
                },
            )),
            desktops: shared.desktops.clone(),
            networks: Networks {
                rayfish: Rayfish::new(shared.rayfish.clone().filter(|_| admin), &account.id),
                tailscale: Tailscale::new(shared.tailscale.clone().filter(|_| admin), &account.id),
            },
            hosting: shared.hosting.clone().filter(|_| admin),
            vault: shared.vault.clone(),
            mcp_flows: Mutex::default(),
            notifications: shared.notifications.clone(),
            starters: Mutex::new(None),
            syncing: Mutex::new(HashSet::new()),
            improvement_ready: Notify::new(),
            index_queue: Mutex::default(),
            improvement_batch: Mutex::default(),
            profile_queue: Mutex::default(),
            profile_ready: Notify::new(),
            stopped: CancellationToken::new(),
        })
    }

    /// A user without Composio, for tests.
    #[doc(hidden)]
    pub fn for_test(store: Store, id: &str) -> Arc<Self> {
        Self::for_test_on(store, id, None)
    }

    /// `for_test`, on a server with `tailscale`.
    pub(crate) fn for_test_on(
        store: Store,
        id: &str,
        tailscale: Option<TailscaleInstall>,
    ) -> Arc<Self> {
        let (notifications, _) = broadcast::channel(16);
        Self::new(
            &Account::new(id),
            &Shared {
                store,
                notifications,
                composio_callback_url: None,
                credential_key: Arc::new(crate::account::credentials::CredentialKey::random()),
                decision: Arc::new(RwLock::new(None)),
                desktops: Arc::default(),
                rayfish: None,
                tailscale,
                hosting: None,
                vault: Arc::default(),
            },
        )
    }

    /// `for_test`, on a server that runs what agents write, with `proxy` for secrets.
    #[cfg(test)]
    pub(crate) fn for_test_hosting(
        store: Store,
        id: &str,
        hosting: crate::apps::custom_mcp::hosted::Hosting,
        proxy: crate::vault::Proxy,
    ) -> Arc<Self> {
        let (notifications, _) = broadcast::channel(16);
        Self::new(
            &Account::new(id),
            &Shared {
                store,
                notifications,
                composio_callback_url: None,
                credential_key: Arc::new(crate::account::credentials::CredentialKey::random()),
                decision: Arc::new(RwLock::new(None)),
                desktops: Arc::default(),
                rayfish: None,
                tailscale: None,
                hosting: Some(hosting),
                vault: Arc::new(proxy.into()),
            },
        )
    }

    /// Saves a secret for `host`, for tests.
    #[cfg(test)]
    pub(crate) async fn save_test_secret(&self, name: &str, value: &str, host: &str) {
        self.add_secret(
            &self.credential_key,
            &name.parse().expect("a secret's name"),
            &value.to_owned().into(),
            &[host.parse().expect("a host")],
        )
        .await
        .expect("saved")
        .expect("a new name");
    }

    /// The user's id, as configured in the server's auth.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Whether the admin invited the user, who then gets only what is shared and runs
    /// nothing on the server's machine.
    pub(crate) fn is_member(&self) -> bool {
        self.store.access().is_member(&self.id)
    }

    /// Whether the user's commands and programs may run on this server: it can run them, and
    /// they are its admin's. A member's would share the machine with everyone else's data.
    pub(crate) fn runs_on_server(&self) -> bool {
        server_shell::available() && !self.is_member()
    }

    /// Whether the user may use the server's keys for `shared_use`.
    pub(crate) fn may_use(&self, shared_use: SharedUse) -> bool {
        self.store.access().allows(&self.id, shared_use)
    }

    /// Jev decision tool, when the server has a key for it that the user may use.
    pub(crate) fn decision(&self) -> Option<Arc<DecisionTool>> {
        if !self.may_use(SharedUse::Decisions) {
            return None;
        }

        self.decision
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The id outside services, such as Composio, know the user by.
    pub fn external_id(&self) -> &str {
        &self.external_id
    }

    /// The user's date in their timezone, UTC when unknown.
    pub async fn today(&self) -> NaiveDate {
        let now = Utc::now();

        match self.timezone().await {
            Some(tz) => now.with_timezone(&tz).date_naive(),
            None => now.date_naive(),
        }
    }

    /// The user's time zone, UTC when unknown.
    pub(crate) async fn zone(&self) -> Tz {
        self.timezone().await.unwrap_or(Tz::UTC)
    }

    /// The user's saved timezone; `None` when it does not read.
    pub(crate) async fn timezone(&self) -> Option<Tz> {
        match self.get_timezone().await {
            Ok(name) => name.parse().ok(),
            Err(e) => {
                log::warn!("timezone not read; user={} error={e:#}", self.id());
                None
            }
        }
    }

    /// Starts the user's Rayfish and Tailscale, the MCP keep-alive, daily MCP update and tool refresh, the hourly feed sync and memory filing,
    /// memory curation every 12 hours and the daily memory log merge.
    pub fn start(self: &Arc<Self>, app: &Arc<App>) {
        tokio::spawn(self.networks.rayfish.clone().run(self.stopped.clone()));
        tokio::spawn(self.networks.tailscale.clone().run(self.stopped.clone()));

        let user = self.clone();
        tokio::spawn(async move {
            let mut ticks = interval(KEEP_ALIVE);
            // The first tick is immediate; the servers connect on first use.
            ticks.tick().await;

            while user.tick(&mut ticks).await {
                user.keep_mcp_alive().await;
            }
        });

        let (tools_app, user) = (app.clone(), self.clone());
        tokio::spawn(async move {
            // Soon after a start too: a server deployed every day would never get to it.
            let mut ticks = interval_at(
                TokioInstant::now() + FIRST_TOOLS_REFRESH,
                TOOLS_REFRESH_SWEEP,
            );

            while user.tick(&mut ticks).await {
                user.refresh_custom_mcp_tools().await;

                if let Err(error) = user.update_telegram().await {
                    log::warn!("telegram: update failed: {error:#}");
                }

                if let Ok(servers) = user.list_custom_mcp().await {
                    let connected: Vec<String> = servers
                        .into_iter()
                        .filter(|server| server.connected)
                        .map(|server| server.id)
                        .collect();
                    crate::memory::profile::spawn(&tools_app, &user, &connected);
                }
            }
        });

        let (scan_app, user) = (app.clone(), self.clone());
        tokio::spawn(async move {
            loop {
                let queued = user.take_profile_queue();
                if !queued.is_empty() {
                    crate::memory::profile::spawn(&scan_app, &user, &queued);
                }

                tokio::select! {
                    _ = user.stopped.cancelled() => break,
                    _ = user.profile_ready.notified() => {}
                }
            }
        });

        let (sync_app, user) = (app.clone(), self.clone());
        tokio::spawn(async move {
            let mut ticks = interval(SYNC_SWEEP);
            ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);

            while user.tick(&mut ticks).await {
                feeds::sync_user(&sync_app, &user, &user.feeds().await).await;
            }
        });

        let user = self.clone();
        tokio::spawn(async move {
            let mut ticks = interval(FILE_SWEEP);

            while user.tick(&mut ticks).await {
                match user.file_memories().await {
                    Ok(0) => {}
                    Ok(filed) => log::info!("filed {filed} memories; user={user}"),
                    Err(error) => log::warn!("unable to file memories: {error}; user={user}"),
                }
            }
        });

        let (graph_app, user) = (app.clone(), self.clone());
        tokio::spawn(async move {
            // Once at start: a job a restart cut off, and vectors of an older model.
            user.refresh_index();

            while !user.stopped.is_cancelled() {
                if let Err(error) = user.improve_next(&graph_app).await {
                    log::warn!("unable to index memory relationships: {error}; user={user}");
                }

                tokio::select! {
                    _ = user.stopped.cancelled() => break,
                    _ = user.improvement_ready.notified() => {}
                }
            }
        });

        let (merge_app, user) = (app.clone(), self.clone());
        tokio::spawn(async move {
            let mut ticks = interval(LOG_MERGE_SWEEP);
            ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);

            while user.tick(&mut ticks).await {
                if background_paused() {
                    // Waiting a day would leave logs older than `LOG_SWEPT`.
                    ticks.reset_after(LOG_MERGE_PAUSED);
                    continue;
                }

                let llm = merge_app.background_llm(user.id());
                let generator = merge_app.generator_at(user.id(), &llm);
                let merging = user.merge_logs(Merge::Apply(generator), LOG_IDLE, Some(LOG_SWEPT));

                match for_job(TurnKind::Background.into(), merging).await {
                    Ok(Merged { summaries: 0, .. }) => {}
                    Ok(merged) => log::info!(
                        "merged {} memory logs into {} summaries; user={user}",
                        merged.logs,
                        merged.summaries
                    ),
                    Err(error) => log::warn!("unable to merge memory logs: {error}; user={user}"),
                }
            }
        });

        let (app, user) = (app.clone(), self.clone());
        tokio::spawn(async move {
            let mut ticks = interval(CURATE_SWEEP);
            ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);

            while user.tick(&mut ticks).await {
                let llm = app.background_llm(user.id());
                let curating = user.curate_if_needed(app.generator_at(user.id(), &llm));
                for_job(TurnKind::Background.into(), curating).await;
                crate::memory::profile::curator::curate_if_needed(&app, &user).await;
            }
        });
    }

    /// Waits for the next tick; false once the user is stopped.
    async fn tick(&self, ticks: &mut Interval) -> bool {
        tokio::select! {
            _ = self.stopped.cancelled() => false,
            _ = ticks.tick() => true,
        }
    }

    /// Ends the loops `start` began.
    pub fn stop(&self) {
        self.stopped.cancel();
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.stopped.is_cancelled()
    }

    /// Queues newly connected apps or custom MCP servers for background profile scanning.
    pub(crate) fn queue_profile_scan(&self, slugs: &[String]) {
        if slugs.is_empty() {
            return;
        }

        let mut queue = crate::lock(&self.profile_queue);
        let mut added = false;

        for slug in slugs {
            if !queue.contains(slug) {
                queue.push(slug.clone());
                added = true;
            }
        }
        drop(queue);

        if added {
            self.profile_ready.notify_one();
        }
    }

    fn take_profile_queue(&self) -> Vec<String> {
        std::mem::take(&mut *crate::lock(&self.profile_queue))
    }

    /// Claims `feed` for one sync, or `None` while another sync has it.
    pub(crate) fn claim_feed(&self, feed: Feed) -> Option<FeedClaim<'_>> {
        let inserted = self
            .syncing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(feed);
        // Built lazily and only once the lock is released: dropping a claim
        // takes the lock and frees the feed.
        inserted.then(|| FeedClaim { user: self, feed })
    }
}

/// Holds a feed for one sync; dropping it lets the next sync in.
pub(crate) struct FeedClaim<'a> {
    user: &'a User,
    feed: Feed,
}

impl Drop for FeedClaim<'_> {
    fn drop(&mut self) {
        self.user
            .syncing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.feed);
    }
}

/// The id, for logs.
impl fmt::Display for User {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.id)
    }
}
