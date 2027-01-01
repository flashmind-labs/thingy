//! Postgres: `Store` and its queries, one file per kind of row, and the migrations list.

mod memory_rows;
mod migrations;
pub(crate) use memory_rows::{MEMORY_CATEGORIES, READ_PREFIX, UNFILED, kept_before};
pub use memory_rows::{
    MemoryKind, MemoryRef, MemoryRefKind, MemoryRow, Origin, Validity, merge_refs,
};
use migrations::{MIGRATIONS, migrate};

use crate::memory::memories::embeddings::Embedders;
use anyhow::Result;
use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use secrecy::{ExposeSecret, SecretString};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{
    borrow::Cow,
    sync::{Arc, OnceLock},
};
use tokio::sync::{Notify, watch};

mod actions;
mod agent_log;
mod alerts;
mod app_notices;
mod apps;
mod backfill;
mod blobs;
mod bots;
mod chat_allows;
pub(crate) use chat_allows::ChatAllow;
mod chat_drafts;
mod chat_picks;
mod chat_shares;
pub(crate) use chat_shares::{
    Asked, AskedShare, CancelledShare, EndedShares, NewShare, PeerAsk, PersonRow, RequestRow,
    Requester, ShareRow, Standing,
};
mod chats;
mod copied_chats;
pub(crate) use copied_chats::{Others, Outside};
mod credentials;
mod cron_jobs;
mod crons;
mod dashboard_folders;
pub(crate) mod dashboards;
mod devices;
mod digest;
mod documents;
mod events;
mod feeds;
mod files;
mod grants;
mod habits;
mod highlights;
mod incoming_shares;
pub(crate) use incoming_shares::{IncomingRow, KeptNonce, NewIncoming, NotAnswered, PendingShare};
mod instance;
pub(crate) use habits::DuplicateHabit;
pub use habits::{HabitDay, HabitStatus, HabitSummary};
mod listeners;
mod location;
mod members;
mod memories;
mod memory_backends;
mod merge;
mod messages;
mod nodes;
mod places;
mod profile;
mod provider_routing;
mod routes;
mod routine_waits;
pub(crate) use routine_waits::{RoutineWait, RoutineWork};
mod runs;
mod saved_cards;
mod secrets;
mod sessions;
mod skills;
mod sources;
mod test_db;
mod update_chats;
pub(crate) use update_chats::{UpdateChat, UpdateChatSeed};
pub use update_chats::{UpdateDetail, UpdateEvent};
mod updates;
mod usage;
mod user_keys;
mod watchers;
mod webhooks;

pub use actions::ActionRow;
pub(crate) use agent_log::Noted;
pub use alerts::AlertRow;
pub use app_notices::{EVENTS_CHANNEL, LoggedNotice};
pub(crate) use apps::AppPermissionRow;
pub use apps::{CustomMcp, McpServerRow};
pub use blobs::{Blobs, PgBlobs};
pub(crate) use bots::AVATAR_COLORS;
pub use bots::{BotRow, BotTool, NewBot, UpdateBot};
pub use credentials::{CredentialRow, GitHubAccountRow, NewCredential, NewGitHubAccount};
pub(crate) use cron_jobs::{ArmedCronJob, decode_schedule};
pub(crate) use crons::{CronRun, LabelSource, RoutineName, RoutineUpdate, UnnamedRoutine};
use dashboard_folders::DashboardFolders;
pub use dashboards::{DashboardQuery, DashboardRow, SaveDashboard};
pub use devices::{PushDevice, PushService, PushToken};
pub use digest::AttentionItem;
pub use documents::{DocumentRow, FoundPage, NewDocument};
pub(crate) use events::{EventRoutine, WebhookEvent};
pub use events::{EventRow, EventState, NewTriage, RecentEvent, TriageRow, TriggerRow, UpdateRow};
pub use feeds::Feed;
pub use files::{NewAttachment, NewFile, NewPicture, PicturesOf};
pub(crate) use grants::{GrantRow, NewGrant};
pub use listeners::{ListenerRow, NewListener, UpdateListener};
pub use location::Location;
pub use members::{Access, Seat};
pub(crate) use memories::MAX_ROWS as MAX_MEMORY_ROWS;
pub(crate) use memories::{
    Candidates, Improvement, Moved, ObservationWrite, Pick, UndoOutcome, time_text,
};
pub use memories::{Fact, Scope, Scored, Superseded, WORDS, WORDS_32, WordEmbedder};
pub(crate) use memory_backends::HONCHO_INTEGRATION_PROVIDER;
pub use memory_backends::{
    DEFAULT_HONCHO_BASE_URL, DEFAULT_HONCHO_MAX_COSINE_DISTANCE, DEFAULT_HONCHO_SAVE_MESSAGES,
    DEFAULT_HONCHO_TIMEOUT_MS, DEFAULT_HONCHO_WORKSPACE_PREFIX, HonchoTarget,
    MAX_HONCHO_TIMEOUT_MS, MIN_HONCHO_TIMEOUT_MS, MemoryBackendRow, honcho_key_fingerprint,
    same_honcho_origin, validate_honcho_base_url, validate_honcho_max_cosine_distance,
    validate_honcho_timeout_ms, validate_honcho_workspace_prefix,
};
pub use merge::{Invite, Inviter, Merge, MergeInto};
pub use messages::{Role, Step, StepBody, StepThought, StoredBody, StoredMessage, TurnRecord};
pub use nodes::{NewNode, NodeRow};
pub use places::{Crossed, NewPlace, NewPlaceRoutine, PlaceRoutine, SavedPlace};
pub use profile::{
    NewPersonProfile, NewProfileEntry, PersonProfileRow, ProfileCurationState, ProfileEntryRow,
    ProfileNote, ProfileRead, StoredNote,
};
pub use runs::{
    CreateRun, CutOff, FinishedTurn, NewRun, RunCheckpoint, RunStatus, SavedTurn, Separator,
    Stranded, SubagentCheckpoint,
};
pub use secrets::{OpenedSecret, SecretAllow, SecretChange, SecretRow};
pub use sessions::{
    ChatMessageHit, ChatSearchFilter, DeletedTurn, FoundSession, Listing, RoutineTitle, SessionRef,
    StoredContext, TitleSource, TurnsToDelete,
};
pub use skills::{NewSkill, Review, SkillPatch, SkillRow};
pub use test_db::{TestDb, TestTurn, test_chat, test_steps, test_turn, test_turn_with};
pub use updates::{Bumped, UpdateHub, start_pruning};
pub use user_keys::{Account, AccountKey, LinkKey, LiveKey, NewKey, SignIn};
pub use webhooks::{NewWebhook, NewWebhookCall, UpdateWebhook, WebhookRow};

/// Most connections one server process opens.
const MAX_CONNECTIONS: u32 = 10;

#[derive(Clone)]
pub struct Store {
    pool: PgPool,
    /// Every user's memories, each tagged with its owner, with a store per embedding model.
    memories: memories::Spaces,
    /// Woken when a user's memories start moving to another embedding model.
    moves_changed: Arc<Notify>,
    /// Woken after any write to `crons`, so the scheduler picks the change up.
    crons_changed: Arc<Notify>,
    /// The bytes of kept files and pictures.
    blobs: Arc<dyn Blobs>,
    /// Where dashboards keep their files, once the server has a folder for them.
    dashboard_folders: Arc<OnceLock<DashboardFolders>>,
    /// Wakes the update streams when a user's log moves.
    updates: Arc<UpdateHub>,
    /// Who the admin is and what they share with members.
    access: Arc<Access>,
    /// Marked after sessions were deleted, with the shares of them.
    sessions_deleted: watch::Sender<()>,
}

fn parse_date(text: Option<&str>) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text?, "%Y-%m-%d").ok()
}

fn format_date(date: Option<NaiveDate>) -> Option<String> {
    date.map(|d| d.format("%Y-%m-%d").to_string())
}

/// `text` as Postgres keeps it: a text or JSONB value cannot hold a NUL, as
/// a command's output reading a binary file can, so each becomes U+FFFD.
fn pg_text(text: &str) -> Cow<'_, str> {
    if text.contains('\0') {
        Cow::Owned(text.replace('\0', "\u{FFFD}"))
    } else {
        Cow::Borrowed(text)
    }
}

/// RFC 3339 in UTC to the second, as clients get times.
fn format_time(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Secs, true)
}

impl Store {
    /// Connects to `url`, migrates the schema and opens the memory store.
    pub async fn open(url: &SecretString, embedders: Embedders) -> Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(MAX_CONNECTIONS)
            .connect(url.expose_secret())
            .await?;
        Self::with_pool(pool, embedders).await
    }

    /// Runs the migrations on `pool` and opens the store on it.
    pub async fn with_pool(pool: PgPool, embedders: Embedders) -> Result<Self> {
        migrate(&pool).await?;
        let memories = memories::Spaces::connect(&pool, embedders).await?;
        memories.adopt_legacy(&pool).await?;
        memories::init_graph(&pool).await?;
        memories::init_checks(&pool).await?;
        memories::init_turn_memories(&pool).await?;
        memories::backfill_times(&pool).await?;
        let access = Arc::new(Self::load_access(&pool).await?);
        Ok(Self {
            blobs: Arc::new(PgBlobs::new(pool.clone())),
            pool,
            memories,
            moves_changed: Arc::new(Notify::new()),
            crons_changed: Arc::new(Notify::new()),
            dashboard_folders: Arc::default(),
            updates: Arc::default(),
            access,
            sessions_deleted: watch::Sender::new(()),
        })
    }

    /// Woken when a user's memories start moving to another embedding model.
    pub fn moves_changed(&self) -> Arc<Notify> {
        self.moves_changed.clone()
    }

    /// Changes each time sessions are deleted, whatever deletes them.
    pub(crate) fn sessions_deleted(&self) -> watch::Receiver<()> {
        self.sessions_deleted.subscribe()
    }

    /// Woken after any write to `crons`.
    pub fn crons_changed(&self) -> Arc<Notify> {
        self.crons_changed.clone()
    }

    /// Wakes the scheduler after a `crons` change; `notify_one` keeps a permit so no write is lost.
    pub(crate) fn notify_crons_changed(&self) {
        self.crons_changed.notify_one();
    }

    /// The pool, for a listener to take a connection of its own.
    pub(crate) fn pool(&self) -> &PgPool {
        &self.pool
    }
}

#[cfg(test)]
#[path = "../tests/store.rs"]
mod tests;
