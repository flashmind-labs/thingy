//! The hub: `App` holds the server's shared state; sign-in is in `admission`, turns start in
//! `submit` and run in `run`.

pub mod admin;
mod admission;
mod agents;
mod auto;
pub(crate) mod choices;
mod context;
mod credits;
pub(crate) mod desktop;
mod device;
mod learning;
mod live_talk;
pub(crate) mod memory_context;
mod notice;
mod notify;
mod owner_models;
mod provider_routing;

pub use provider_routing::BackgroundModel;
mod run;
mod skills;
mod starters;
mod submit;
pub(crate) mod terminals;
#[cfg(test)]
pub(crate) mod testing;
mod vault;
mod voice;

pub use live_talk::TalkError;
pub use notice::{Answer, Draws, Message, Reach, UserNotice};
pub use voice::LiveTranscription;

use crate::agent::metering::for_job;
use crate::{
    AsyncMutex,
    account::credentials::CredentialKey,
    account::instance::{Instance, InstanceConfig},
    account::user::{Shared, User},
    agent::compaction::{self, Summarizer},
    agent::decision::DecisionTool,
    agent::images::Describer,
    agent::live::LiveRun,
    agent::models::ModelChoices,
    agent::titles,
    agent::tool_attachments::RecentAttachments,
    apps::{Composio, ComposioSettings},
    config::RoleModel,
    memory::starters::Generator,
    protocol::DeviceKind,
    store::{Account, SessionRef, Store},
    tools::Transitous,
    tools::search::SearchTool,
    voice::realtime::Brains,
    voice::stt::{RealtimeStt, Unavailable},
    voice::{Voice, VoiceConfig},
};
use anyhow::Result;
use flashmind::types::{AgentLlmConfig, LlmProvider, Model, ProviderPreferences, ReasoningLevel};
use iroh::EndpointId;
use secrecy::SecretString;
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex, PoisonError, RwLock, atomic::AtomicBool},
    time::Duration,
};
use tokio::sync::broadcast;
use uuid::Uuid;

/// How long a stop waits for its run to save.
const STOPPING_WAIT: Duration = Duration::from_secs(10);

/// The server's shared state: storage, users, models and integrations.
pub struct App {
    pub store: Store,
    /// Notices for the phones; each stream keeps only its user's.
    pub notifications: broadcast::Sender<UserNotice>,
    /// The model behind runs, titles and starters.
    provider: Arc<dyn LlmProvider>,
    /// Model, reasoning and token budget for every run; each run adds its user.
    llm: AgentLlmConfig,
    /// The optional tools each run gets.
    tools: RunTools,
    /// Describes images; without it only a model that sees them can.
    vision_model: Option<Model>,
    /// What users may run their own turns on.
    pub models: ModelChoices,
    /// The models the owner picked, over the config's.
    picked: RwLock<owner_models::Picked>,
    /// OpenRouter's models, kept a while for the picker.
    catalog: owner_models::Catalog,
    /// The server's OpenRouter balance, kept a few seconds for the app's header.
    credits: credits::OpenRouterCredits,
    /// What a new `User` is built from.
    shared: Shared,
    /// Every user signed in since the server started, by id.
    users: Mutex<HashMap<String, Arc<User>>>,
    /// Runs in progress, with their event feed.
    runs: AsyncMutex<HashMap<String, Arc<LiveRun>>>,
    /// Questions sent to a phone, keyed by query id, waiting for its answer.
    device_queries: device::DeviceQueries,
    /// Command sessions kept running for chats, and their secret cards.
    terminals: terminals::Terminals,
    /// Choice cards of `ask_user`, waiting for the user.
    choices: choices::Choices,
    /// The users' Macs linked now, which the assistant can use.
    desktops: Arc<desktop::Desktops>,
    /// Set once the server starts stopping.
    shutting_down: AtomicBool,
    /// Set once the server stops taking prompts, to let running turns end.
    draining: AtomicBool,
    /// Speaks voice notes and transcribes spoken replies.
    voice: Voice,
    /// Transcribes speech live, for `Transcribe`.
    realtime: Arc<dyn RealtimeStt>,
    /// Live transcriptions running at once, server-wide.
    live_transcriptions: voice::LiveSlots,
    /// The realtime live engines set up here (`LiveTalk`).
    brains: Brains,
    /// The server's public base URL / custom domain for inbound webhooks (DB overrides config).
    public_url: RwLock<Option<String>>,
    /// The local HTTP listen address, for setting up tunnels/proxies.
    http_listen: Option<SocketAddr>,
    /// The server's public endpoint ID, returned by `GET /server`.
    server_id: Option<EndpointId>,
    /// Account events on their way to the agent (see `crate::routines::events`).
    pub events: crate::routines::events::Hub,
    /// Sub-agent runs: event triage, and the agents chat turns spawn.
    pub subagents: crate::agent::subagents::Subagents,
    /// The agents running in chat turns, and their calls waiting for the user.
    agents: agents::Agents,
    /// The server's one owner (see `crate::account::instance`).
    instance: Instance,
    /// Agents that read finished chats over (see `crate::memory::watchers`).
    pub watchers: crate::memory::watchers::Hub,
    /// Seals and opens users' credentials.
    pub credential_key: Arc<CredentialKey>,
    /// The proxy commands with secrets go through, started on first use.
    vault: tokio::sync::OnceCell<Option<crate::vault::Proxy>>,
    /// The model the memory keeper runs on after each turn.
    memory_model: RoleModel,
    /// The config's other models for work beside the chats, for routing.
    background_models: Vec<BackgroundModel>,
    /// One lock per chat, so its memory captures run in order.
    captures: Mutex<HashMap<Uuid, Arc<AsyncMutex<()>>>>,
}

/// Optional server-credentialed tools and single-user settings, as `App::new` takes them.
#[derive(Default)]
pub struct ServerTools {
    pub search: Option<Arc<SearchTool>>,
    /// Firecrawl key for scraping, mapping, crawling and extracting pages.
    pub firecrawl_key: Option<SecretString>,
    pub decision: Option<Arc<DecisionTool>>,
    /// Composio apps the user connects from the phone.
    pub composio: Option<ComposioSettings>,
    /// Describes images; see `Config::vision_model`.
    pub vision_model: Option<Model>,
    /// Transit routes for `get_route`.
    pub transitous: Option<Arc<Transitous>>,
    /// The models voice notes use.
    pub voice: VoiceConfig,
    /// Live transcription; `None` answers `Transcribe` with `Unavailable`.
    pub realtime: Option<Arc<dyn RealtimeStt>>,
    /// Mistral, which transcribes spoken replies when set.
    pub mistral: Option<Arc<dyn LlmProvider>>,
    /// ElevenLabs, which speaks voice notes and live lines when set.
    pub speaker: Option<Arc<dyn LlmProvider>>,
    /// The server's owner and name; the default lets the first key own it.
    pub instance: InstanceConfig,
    /// Seals users' credentials; `None` makes a process-lifetime key, for tests.
    pub credential_key: Option<CredentialKey>,
    /// The realtime live engines; none by default.
    pub brains: Brains,
    /// The memory keeper's model (`memory_model`); without it, the assistant's model without thinking.
    pub memory_model: Option<RoleModel>,
    /// The config's models for work beside the chats besides the memory
    /// keeper's, such as event triage, which Settings routes.
    pub background_models: Vec<BackgroundModel>,
    /// The OpenRouter key, for the balance the app shows; none shows no balance.
    pub openrouter_key: Option<SecretString>,
    /// The server's public base URL / custom domain for inbound webhooks.
    pub public_url: Option<String>,
    /// The local HTTP listen address, for setting up tunnels/proxies.
    pub http_listen: Option<SocketAddr>,
    /// The server's public endpoint ID, returned by `GET /server`.
    pub server_id: Option<EndpointId>,
}

/// The part of `ServerTools` a run registers itself.
struct RunTools {
    search: Option<Arc<SearchTool>>,
    firecrawl_key: Option<SecretString>,
    decision: Option<Arc<DecisionTool>>,
    transitous: Option<Arc<Transitous>>,
}

/// A job a model does, each with its own pick: the turns, and the work beside them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum TurnKind {
    /// A typed message.
    Chat,
    /// Said aloud: live mode or voice drive, or a turn resuming one.
    Voice,
    /// The memory keeper, and the work beside the chats with no pick of its own.
    Background,
    /// Agents a turn starts with `spawn_agent`.
    SubAgents,
    /// A routine's or an event's turn.
    Routines,
    /// Sorting new events from connected apps.
    EventTriage,
    /// The chat review that writes skills.
    SkillReviewer,
    /// The chat review that notes improvements.
    ImprovementReviewer,
    /// Chat titles, starter suggestions, follow-up checks and compaction summaries.
    Helpers,
}

impl TurnKind {
    /// Every job, in the order Settings lists them.
    pub(crate) const ALL: [Self; 9] = [
        Self::Chat,
        Self::SubAgents,
        Self::Routines,
        Self::Voice,
        Self::Background,
        Self::SkillReviewer,
        Self::ImprovementReviewer,
        Self::EventTriage,
        Self::Helpers,
    ];

    /// The job whose pick it runs on while it has none of its own.
    pub(crate) fn follows(self) -> Option<Self> {
        match self {
            Self::SubAgents | Self::Routines | Self::Helpers => Some(Self::Chat),
            Self::EventTriage | Self::SkillReviewer | Self::ImprovementReviewer => {
                Some(Self::Background)
            }
            Self::Chat | Self::Voice | Self::Background => None,
        }
    }
}

/// Who a connection signed in as.
pub struct SignedIn {
    pub user: Arc<User>,
    pub device: DeviceKind,
    /// The key that made the account, which may link and remove others.
    pub primary: bool,
}

/// How a connection's key may use the server.
pub enum Admission {
    SignedIn(SignedIn),
    /// The key was linked and then removed.
    Revoked,
    /// A key of an account that does not own the server.
    NotInvited,
    /// An unlinked key once the server has an owner: it may only join the owner with a code.
    Guest,
}

impl App {
    pub fn new(
        store: Store,
        provider: Arc<dyn LlmProvider>,
        llm: AgentLlmConfig,
        tools: ServerTools,
        models: ModelChoices,
    ) -> Arc<Self> {
        let ServerTools {
            search,
            firecrawl_key,
            decision,
            composio,
            vision_model,
            transitous,
            voice,
            realtime,
            mistral,
            speaker,
            instance,
            credential_key,
            brains,
            memory_model,
            background_models,
            openrouter_key,
            public_url,
            http_listen,
            server_id,
        } = tools;
        let (notifications, _) = broadcast::channel(64);
        let provider: Arc<dyn LlmProvider> = Arc::new(RecentAttachments::new(provider));

        let credential_key = Arc::new(credential_key.unwrap_or_else(CredentialKey::random));
        let shared = Shared {
            store: store.clone(),
            notifications: notifications.clone(),
            composio: composio.map(|settings| Arc::new(Composio::new(settings))),
            credential_key: credential_key.clone(),
            decision: decision.clone(),
            desktops: Arc::default(),
        };
        let desktops = shared.desktops.clone();
        let voice = Voice::new(provider.clone(), mistral, voice);
        let voice = match speaker {
            Some(speaker) => voice.speaking_with(speaker),
            None => voice,
        };
        let subagents = crate::agent::subagents::Subagents::new(provider.clone(), llm.clone());
        let memory_model = memory_model.unwrap_or_else(|| RoleModel {
            model: llm.model.clone(),
            thinking: ReasoningLevel::Off,
        });
        Arc::new(Self {
            store,
            notifications,
            provider,
            llm,
            vision_model,
            models,
            picked: RwLock::default(),
            catalog: owner_models::Catalog::default(),
            credits: credits::OpenRouterCredits::new(openrouter_key),
            tools: RunTools {
                search,
                firecrawl_key,
                decision,
                transitous,
            },
            shared,
            users: Mutex::new(HashMap::new()),
            runs: AsyncMutex::new(HashMap::new()),
            device_queries: device::DeviceQueries::default(),
            terminals: terminals::Terminals::default(),
            choices: choices::Choices::default(),
            desktops,
            shutting_down: AtomicBool::new(false),
            draining: AtomicBool::new(false),
            voice,
            realtime: realtime.unwrap_or_else(|| Arc::new(Unavailable)),
            live_transcriptions: voice::LiveSlots::default(),
            brains,
            public_url: RwLock::new(
                public_url
                    .map(|url| url.trim().trim_end_matches('/').to_owned())
                    .filter(|url| !url.is_empty()),
            ),
            http_listen,
            server_id,
            events: crate::routines::events::Hub::default(),
            subagents,
            agents: agents::Agents::default(),
            instance: Instance::new(instance),
            watchers: crate::memory::watchers::Hub::default(),
            credential_key,
            vault: tokio::sync::OnceCell::new(),
            memory_model,
            background_models,
            captures: Mutex::default(),
        })
    }

    /// The server's Firecrawl search tool, if configured.
    pub(crate) fn search(&self) -> Option<Arc<SearchTool>> {
        self.tools.search.clone()
    }

    /// The server's configured public base URL / custom domain, if any.
    pub fn public_url(&self) -> Option<String> {
        self.public_url
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Loads any saved `public_url` from `server_settings`, overriding `config.toml`.
    pub async fn load_public_url(&self) -> Result<()> {
        if let Some(saved) = self.store.public_url().await? {
            let trimmed = saved.trim().trim_end_matches('/').to_owned();
            if !trimmed.is_empty() {
                *self
                    .public_url
                    .write()
                    .unwrap_or_else(PoisonError::into_inner) = Some(trimmed);
            }
        }
        Ok(())
    }

    /// Saves `url` as the server's public base URL in `server_settings` and updates live state.
    pub async fn set_public_url(&self, url: Option<String>, by: &str) -> Result<()> {
        let normalized = url
            .map(|value| value.trim().trim_end_matches('/').to_owned())
            .filter(|value| !value.is_empty());
        self.store.set_public_url(normalized.as_deref(), by).await?;
        *self
            .public_url
            .write()
            .unwrap_or_else(PoisonError::into_inner) = normalized;
        Ok(())
    }

    /// The local HTTP listen address, when known.
    pub fn http_listen(&self) -> Option<SocketAddr> {
        self.http_listen
    }

    /// The server's public endpoint ID (returned by `GET /server`), when known.
    pub fn server_id(&self) -> Option<EndpointId> {
        self.server_id
    }

    /// The signed in user with `id`.
    pub fn user(&self, id: &str) -> Option<Arc<User>> {
        self.users
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
    }

    /// Every user started so far.
    pub fn users(&self) -> Vec<Arc<User>> {
        self.users
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }

    /// Starts every known user, so their crons and feeds run without a connection.
    pub async fn start_users(self: &Arc<Self>) -> Result<()> {
        for account in self.store.accounts().await? {
            self.start_user(&account);
        }

        Ok(())
    }

    /// After `source` merged into `target`: stops the gone account and restarts the target.
    pub async fn merged(self: &Arc<Self>, source: &str, target: &str) -> Result<()> {
        let account = self
            .store
            .account(target)
            .await?
            .ok_or_else(|| anyhow::anyhow!("account {target} is gone"))?;
        let old = {
            let mut users = self.users.lock().unwrap_or_else(PoisonError::into_inner);
            [users.remove(source), users.remove(target)]
        };

        for user in old.into_iter().flatten() {
            user.stop();
        }

        self.start_user(&account);
        Ok(())
    }

    /// The user behind `account`, started if it was not.
    pub fn user_for(self: &Arc<Self>, account: &Account) -> Arc<User> {
        self.start_user(account)
    }

    fn start_user(self: &Arc<Self>, account: &Account) -> Arc<User> {
        let id = &account.id;
        let mut users = self.users.lock().unwrap_or_else(PoisonError::into_inner);

        if let Some(user) = users.get(id) {
            return user.clone();
        }

        let user = User::new(account, &self.shared);
        users.insert(id.clone(), user.clone());
        // `start` only spawns, so holding the lock here is fine.
        user.start(self);
        log::info!("user started; user={id}");
        user
    }

    /// The model a job of `kind` runs on: the owner's pick, else the pick of the job it
    /// follows, else the config's: the server's default for a chat and the
    /// `[voice] turn_model` for a voice turn, so spoken replies come fast. A pick an older
    /// app stored or sent is ignored.
    pub(crate) fn model_for(&self, kind: TurnKind) -> Model {
        self.job_pick(kind)
            .unwrap_or_else(|| self.config_model(kind))
    }

    /// The owner's pick for `kind`, else for the job it follows; `None` runs it on the
    /// config's model. Every job's model is resolved here.
    pub(crate) fn job_pick(&self, kind: TurnKind) -> Option<Model> {
        self.owner_pick(kind)
            .or_else(|| kind.follows().and_then(|parent| self.owner_pick(parent)))
    }

    /// The owner's thinking level for `kind`, else for the job it follows; `None`
    /// thinks as the config says.
    pub(crate) fn thinking_pick(&self, kind: TurnKind) -> Option<ReasoningLevel> {
        self.owner_thinking(kind).or_else(|| {
            kind.follows()
                .and_then(|parent| self.owner_thinking(parent))
        })
    }

    /// The assistant's model settings on the model and thinking level jobs of `kind`
    /// run on, with its routing.
    pub(crate) fn llm_for(&self, kind: TurnKind) -> AgentLlmConfig {
        let mut llm = self.llm.clone();
        llm.reasoning = self.thinking_for(kind);

        if let Some(model) = self.job_pick(kind) {
            llm.provider_preferences = self.routing_for(&model);
            llm.model = model;
        }

        llm
    }

    /// The provider routing a turn on `model` sends: its own from the config, else the
    /// server's, which keeps to zero data retention.
    pub(crate) fn routing_for(&self, model: &Model) -> Option<ProviderPreferences> {
        self.models
            .routing(model)
            .or(self.llm.provider_preferences.as_ref())
            .cloned()
    }

    /// How long the model reasons on a job of `kind`: the owner's pick, else the pick of
    /// the job it follows, else the config's, such as the `[voice] turn_thinking` for a
    /// voice turn.
    pub(crate) fn thinking_for(&self, kind: TurnKind) -> ReasoningLevel {
        self.thinking_pick(kind)
            .unwrap_or_else(|| self.config_thinking(kind))
    }

    /// The image describer: the configured vision model, or `own` when it sees images.
    fn describer(&self, user: &User, own: &Model, sees_images: bool) -> Option<Describer> {
        let model = self
            .vision_model
            .clone()
            .or_else(|| sees_images.then(|| own.clone()))?;
        Some(Describer {
            provider: self.provider.clone(),
            model,
            user: user.id().to_owned(),
        })
    }

    /// Summarizes sessions that are long and have gone quiet.
    pub async fn compact_idle_sessions(&self) {
        for_job(
            TurnKind::Helpers.into(),
            compaction::compact_idle(&self.store, self.summarizer()),
        )
        .await;
    }

    /// How full the context of `user`'s chat `session` is; `None` when they
    /// have no such chat.
    pub async fn context_usage(
        &self,
        user: &User,
        session: Uuid,
    ) -> Result<Option<crate::protocol::ContextUsage>> {
        if !user.owns_session(session).await? {
            return Ok(None);
        }

        let session = SessionRef {
            user: user.id().to_owned(),
            id: session,
        };
        compaction::usage(&self.store, self.summarizer(), &session)
            .await
            .map(Some)
    }

    /// Compacts `session` in the background when its last prompt on `model` hit its
    /// user's limit, unless they turned auto-compact off.
    pub(super) fn compact_after_turn(
        self: &Arc<Self>,
        session: SessionRef,
        model: Model,
        prompt_tokens: u32,
    ) {
        let app = self.clone();
        tokio::spawn(async move {
            let settings = match app.store.compaction_settings(&session.user).await {
                Ok(settings) => settings,
                Err(error) => {
                    log::warn!(
                        "reading compaction settings failed: {error:#}; session={}",
                        session.id
                    );
                    return;
                }
            };
            let window = app.provider.context_window(&model).await;
            let Some(limit) = compaction::compact_at(window, &settings) else {
                return;
            };

            if prompt_tokens < limit {
                return;
            }

            let summary = app.owner_pick(TurnKind::Helpers).unwrap_or(model);
            let compacting = compaction::compact_session(
                &app.store,
                app.provider.as_ref(),
                &summary,
                &session,
                limit,
            );
            for_job(TurnKind::Helpers.into(), compacting).await;
        });
    }

    /// Retitles sessions that changed and have gone quiet.
    pub async fn retitle_idle_sessions(&self) {
        let llm = self.llm_for(TurnKind::Helpers);
        let retitling = titles::retitle_idle(&self.store, self.provider.as_ref(), &llm);
        let retitled = for_job(TurnKind::Helpers.into(), retitling).await;

        for session in retitled {
            let _ = self
                .notifications
                .send(UserNotice::changed(&session.user, ""));
        }
    }

    /// Names the routines waiting for a name from their task.
    pub async fn name_routines(&self) {
        let llm = self.llm_for(TurnKind::Helpers);
        let naming = titles::name_pending_routines(&self.store, self.provider.as_ref(), &llm);
        let named = for_job(TurnKind::Helpers.into(), naming).await;

        if named > 0 {
            log::info!("named routines from their task; count={named}");
        }
    }

    /// A new name for a routine that does `task`, made for `user` to pick; nothing is saved.
    pub(crate) async fn suggest_routine_name(&self, user: &str, task: &str) -> Result<String> {
        let llm = self.llm_for(TurnKind::Helpers);
        let generator = self.generator_on(user, &llm);
        for_job(
            TurnKind::Helpers.into(),
            titles::name_routine(&generator, task),
        )
        .await
    }

    /// The Composio account, when the server has a key.
    pub(crate) fn composio(&self) -> Option<&Arc<Composio>> {
        self.shared.composio.as_ref()
    }

    /// Jev, when the server has an OpenRouter key.
    pub fn decision(&self) -> Option<&DecisionTool> {
        self.tools.decision.as_deref()
    }

    /// Summarizes each session on the model its chat ran on.
    fn summarizer(&self) -> Summarizer<'_> {
        Summarizer {
            provider: self.provider.as_ref(),
            models: &self.models,
            default: &self.llm.model,
            summary: self.owner_pick(TurnKind::Helpers),
        }
    }

    /// Plain completions on `llm` for `user`, metered to them.
    pub(crate) fn generator_on<'a>(
        &'a self,
        user: &'a str,
        llm: &'a AgentLlmConfig,
    ) -> Generator<'a> {
        Generator {
            provider: self.provider.as_ref(),
            llm,
            user,
            reasoning: ReasoningLevel::Low,
        }
    }

    /// The assistant's model settings, such as its provider routing.
    pub fn llm(&self) -> &AgentLlmConfig {
        &self.llm
    }

    /// Plain completions on the assistant's model for `user`.
    pub fn generator<'a>(&'a self, user: &'a str) -> Generator<'a> {
        Generator {
            provider: self.provider.as_ref(),
            llm: &self.llm,
            user,
            reasoning: ReasoningLevel::Low,
        }
    }

    /// Plain completions on `llm` for `user`, at its thinking level.
    pub(crate) fn generator_at<'a>(
        &'a self,
        user: &'a str,
        llm: &'a AgentLlmConfig,
    ) -> Generator<'a> {
        Generator {
            reasoning: llm.reasoning,
            ..self.generator_on(user, llm)
        }
    }

    /// [`Self::generator`] without thinking, for background memory passes nobody waits on.
    pub fn background_generator<'a>(&'a self, user: &'a str) -> Generator<'a> {
        Generator {
            reasoning: ReasoningLevel::Off,
            ..self.generator(user)
        }
    }
}

#[cfg(test)]
#[path = "../tests/app.rs"]
mod tests;
