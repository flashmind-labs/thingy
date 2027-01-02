//! The hub: `App` holds the server's shared state; sign-in is in `admission`, turns start in
//! `submit` and run in `run`.

pub mod admin;
mod admission;
mod agents;
mod auto;
mod cloudflare;
pub(crate) mod context;
pub(crate) mod desktop;
mod learning;
mod providers;
mod questions;
pub(crate) use learning::MEMORY_WORTH;
use providers::{
    credits, maker_icons, owner_models, provider_auth, provider_routing, server_keys, voice_models,
};
use questions::device;
pub(crate) use questions::{choices, terminals};
mod live_talk;
pub(crate) mod memory_context;
mod notice;
mod notify;
mod people;

pub use provider_auth::ProviderAuthRuntime;
pub use provider_routing::BackgroundModel;
pub(crate) use server_keys::clean_key;
pub use server_keys::{ConfigServiceKeys, ServerKeysRuntime, build_realtime, build_speaker};
mod run;
pub(crate) mod shares;
mod skills;
mod starters;
mod submit;
#[cfg(test)]
pub(crate) mod testing;
mod vault;
mod voice;

pub use live_talk::TalkError;
pub use notice::{Answer, Draws, Message, Reach, Sight, UserNotice};
pub(crate) use owner_models::{display_model_id, openrouter_model};
pub use shares::{ShareTimes, Shares, Sharing};
pub(crate) use vault::VaultProxy;
pub use voice::LiveTranscription;

use crate::agent::metering::{as_agent, carry_metering, for_job};
use crate::browser::{Browser, BrowserHost, Browsers};
use crate::protocol::AgentName;
use crate::{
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
    config::{MemoryDefaultsConfig, RoleModel},
    memory::starters::Generator,
    protocol::{DeviceKind, SharedUse},
    store::{Account, Seat, SessionRef, Store},
    tools::Transitous,
    tools::pictures::Pictures,
    tools::search::{SearchTool, WebAccess},
    voice::realtime::Brains,
    voice::stt::{RealtimeStt, Unavailable},
    voice::{Voice, VoiceConfig},
};
use anyhow::Result;
use flashmind::types::{AgentLlmConfig, LlmProvider, Model, ProviderPreferences, ReasoningLevel};
use futures::{FutureExt, future::BoxFuture};
use iroh::EndpointId;
use secrecy::SecretString;
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex, PoisonError, RwLock, atomic::AtomicBool},
    time::Duration,
};
use thingy_proto::owner::Owner;
use tokio::sync::{broadcast, watch};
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
    /// The models each person picked, over the config's.
    picked: RwLock<HashMap<Seat, owner_models::Picked>>,
    /// OpenRouter's models, kept a while for the picker.
    pub(crate) catalog: owner_models::Catalog,
    /// The server's OpenRouter balance, kept a few seconds for the app's header.
    credits: credits::OpenRouterCredits,
    /// The server's ElevenLabs subscription balance, kept briefly for the app's header.
    elevenlabs_credits: credits::ElevenLabsCreditsReader,
    /// Live OAuth state for ChatGPT and OpenRouter providers, when enabled.
    provider_auth: Option<Arc<ProviderAuthRuntime>>,
    /// Live configurable server API keys (Firecrawl, ElevenLabs, Mistral, OpenAI).
    server_keys: Arc<ServerKeysRuntime>,
    /// What a new `User` is built from.
    shared: Shared,
    /// Every user signed in since the server started, by id.
    users: Mutex<HashMap<String, Arc<User>>>,
    /// Runs in progress, with their event feed. A watch, so shutdown waits for the last to end
    /// without polling.
    runs: watch::Sender<HashMap<String, Arc<LiveRun>>>,
    /// Concurrent in-place Photo Studio image edits, keyed by `(user_id, request_id)` for cancellation.
    pub(super) image_edits: Mutex<HashMap<(String, Uuid), flashmind::core::CancellationToken>>,
    /// Saves a chat's runs one at a time.
    starting: PerChat,
    /// Questions sent to a phone, keyed by query id, waiting for its answer.
    device_queries: device::DeviceQueries,
    /// Command sessions kept running for chats, and their secret cards.
    terminals: terminals::Terminals,
    /// Choice cards of `ask_user`, waiting for the user.
    choices: choices::Choices,
    /// The browsers agents use on this server.
    pub(crate) browsers: Browsers,
    /// The users' Macs linked now, which the assistant can use.
    desktops: Arc<desktop::Desktops>,
    /// Routines whose waiting work is starting (see `crate::routines::waits`).
    pub(crate) resuming: crate::routines::waits::Resuming,
    /// Set once the server starts stopping.
    shutting_down: AtomicBool,
    /// Set once the server stops taking prompts, to let running turns end.
    draining: AtomicBool,
    /// Speaks voice notes and transcribes spoken replies.
    voice: Arc<Voice>,
    /// The owner's pick of what hears them, over the server's own.
    voice_input_pick: RwLock<Option<voice_models::VoiceInput>>,
    voice_catalog: Arc<voice_models::VoiceCatalog>,
    /// Model makers' logos from OpenRouter.
    pub(crate) maker_icons: maker_icons::MakerIcons,
    /// Transcribes speech live, for `Transcribe`.
    realtime: RwLock<Arc<dyn RealtimeStt>>,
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
    /// Publishes the server on the owner's Cloudflare domain.
    cloudflare: cloudflare::Cloudflare,
    /// Account events on their way to the agent (see `crate::routines::events`).
    pub events: crate::routines::events::Hub,
    /// Connections kept open to outside event streams (see `crate::routines::listeners`).
    pub listeners: crate::routines::listeners::Hub,
    /// Sub-agent runs: event triage, and the agents chat turns spawn.
    pub subagents: crate::agent::subagents::Subagents,
    /// The agents running in chat turns, and their calls waiting for the user.
    agents: agents::Agents,
    /// Chat text shared with other servers.
    shares: Arc<Shares>,
    /// The server's one owner (see `crate::account::instance`).
    instance: Instance,
    /// Agents that read finished chats over (see `crate::memory::watchers`).
    pub watchers: crate::memory::watchers::Hub,
    /// Seals and opens users' credentials.
    pub credential_key: Arc<CredentialKey>,
    /// The proxy commands with secrets go through, started on first use.
    vault: Arc<VaultProxy>,
    /// The model the memory keeper runs on after each turn.
    memory_model: RoleModel,
    /// The config's other models for work beside the chats, for routing.
    background_models: Vec<BackgroundModel>,
    /// Runs a chat's memory captures in order.
    captures: PerChat,
    /// Pictures found for cards.
    pictures: Pictures,
    /// Compacts a chat once at a time.
    compactions: PerChat,
    /// Removed member ids whose external memory wipe failed transiently once, allowing a second
    /// explicit `DeleteMemberData` request to proceed locally if the remote endpoint stays dead.
    pub(super) failed_member_wipes: Mutex<HashMap<String, std::time::Instant>>,
}

/// The lock `locks` keeps for `chat`; locks nobody holds are dropped.
/// Work that runs one at a time in each chat, and at once in different ones.
#[derive(Default)]
struct PerChat(Mutex<HashMap<Uuid, Arc<Owner<()>>>>);

impl PerChat {
    /// What `work` gives, once what `chat` waits for is done. It runs in a task of its own, so
    /// it sees no task-local of the caller.
    async fn run<T: Send + 'static>(&self, chat: Uuid, work: BoxFuture<'static, T>) -> T {
        let owner = {
            let mut chats = crate::lock(&self.0);
            chats.retain(|_, owner| Arc::strong_count(owner) > 1);
            chats.entry(chat).or_default().clone()
        };
        owner.run(|()| work).await
    }
}

/// Optional server-credentialed tools and single-user settings, as `App::new` takes them.
#[derive(Default)]
pub struct ServerTools {
    pub search: Option<Arc<SearchTool>>,
    /// Firecrawl key for scraping, mapping, crawling and extracting pages.
    pub firecrawl_key: Option<SecretString>,
    pub decision: Option<Arc<DecisionTool>>,
    /// Where Composio sends the browser after a user connects an app.
    pub composio_callback_url: Option<String>,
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
    /// The ElevenLabs key, for the subscription balance the app shows; none shows no balance.
    pub elevenlabs_key: Option<SecretString>,
    /// The server's public base URL / custom domain for inbound webhooks.
    pub public_url: Option<String>,
    /// The local HTTP listen address, for setting up tunnels/proxies.
    pub http_listen: Option<SocketAddr>,
    /// The server's public endpoint ID, returned by `GET /server`.
    pub server_id: Option<EndpointId>,
    /// Whether chats can be shared with other servers; off by default.
    pub sharing: Sharing,
    /// How long shares live and how soon a server is asked again.
    pub share_times: ShareTimes,
    /// How long a command session may be left alone before it is stopped; `None` for the usual
    /// time.
    pub command_idle: Option<Duration>,
    /// Live OAuth provider runtime (ChatGPT + OpenRouter hot-swap).
    pub provider_auth: Option<Arc<ProviderAuthRuntime>>,
    /// Live configurable server service keys runtime.
    pub server_keys: Option<Arc<ServerKeysRuntime>>,
    /// How the server runs browsers; `None` finds its own, which only its container has.
    pub browser: Option<BrowserHost>,
}

/// The part of `ServerTools` a run registers itself.
struct RunTools {
    search: RwLock<Option<Arc<SearchTool>>>,
    firecrawl_key: RwLock<Option<SecretString>>,
    decision: Arc<RwLock<Option<Arc<DecisionTool>>>>,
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
    /// Sorting new events from connected apps, and the turns they wake.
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
    pub(crate) const ALL: [Self; 8] = [
        Self::Chat,
        Self::SubAgents,
        Self::Voice,
        Self::Background,
        Self::SkillReviewer,
        Self::ImprovementReviewer,
        Self::EventTriage,
        Self::Helpers,
    ];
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
    /// A key of an account that neither owns the server nor is a member of it.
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
            composio_callback_url,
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
            elevenlabs_key,
            public_url,
            http_listen,
            server_id,
            sharing,
            share_times,
            command_idle,
            provider_auth,
            server_keys,
            browser,
        } = tools;
        let (notifications, _) = broadcast::channel(64);
        let provider: Arc<dyn LlmProvider> = Arc::new(RecentAttachments::new(provider));
        let decision = Arc::new(RwLock::new(decision));

        let credential_key = Arc::new(credential_key.unwrap_or_else(CredentialKey::random));
        let vault = Arc::<VaultProxy>::default();
        let memory_defaults = Arc::<RwLock<MemoryDefaultsConfig>>::default();
        let shared = Shared {
            store: store.clone(),
            notifications: notifications.clone(),
            composio_callback_url,
            credential_key: credential_key.clone(),
            decision: decision.clone(),
            memory_defaults,
            desktops: Arc::default(),
            rayfish: crate::apps::rayfish::Install::find(),
            tailscale: crate::apps::tailscale::Install::find(),
            hosting: crate::apps::custom_mcp::hosted::Hosting::find(),
            vault: vault.clone(),
        };
        let desktops = shared.desktops.clone();
        let voice = Voice::new(provider.clone(), mistral, voice);
        let voice = match speaker {
            Some(speaker) => voice.speaking_with(speaker),
            None => voice,
        };
        voice.set_scribe(elevenlabs_key.clone());
        let subagents = crate::agent::subagents::Subagents::new(provider.clone(), llm.clone());
        let memory_model = memory_model.unwrap_or_else(|| RoleModel {
            model: llm.model.clone(),
            thinking: ReasoningLevel::Off,
        });
        let instance = Instance::new(instance);
        let shares = Shares::new(shares::SharesSetup {
            sharing,
            times: share_times,
            store: store.clone(),
            notifications: notifications.clone(),
            credential_key: credential_key.clone(),
            name: instance.given_name().map(str::to_owned),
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
            elevenlabs_credits: credits::ElevenLabsCreditsReader::new(elevenlabs_key),
            provider_auth,
            server_keys: server_keys.unwrap_or_else(|| {
                Arc::new(ServerKeysRuntime::from_config(&ConfigServiceKeys {
                    firecrawl: firecrawl_key.clone(),
                    ..Default::default()
                }))
            }),
            tools: RunTools {
                search: RwLock::new(search),
                firecrawl_key: RwLock::new(firecrawl_key),
                decision,
                transitous,
            },
            shared,
            users: Mutex::new(HashMap::new()),
            runs: watch::Sender::default(),
            image_edits: Mutex::new(HashMap::new()),
            starting: PerChat::default(),
            device_queries: device::DeviceQueries::default(),
            terminals: terminals::Terminals::new(command_idle),
            choices: choices::Choices::default(),
            browsers: Browsers::new(browser.or_else(BrowserHost::find)),
            desktops,
            shutting_down: AtomicBool::new(false),
            draining: AtomicBool::new(false),
            voice: Arc::new(voice),
            voice_input_pick: RwLock::default(),
            voice_catalog: Arc::default(),
            maker_icons: maker_icons::MakerIcons::default(),
            realtime: RwLock::new(realtime.unwrap_or_else(|| Arc::new(Unavailable))),
            live_transcriptions: voice::LiveSlots::default(),
            brains,
            public_url: RwLock::new(
                public_url
                    .map(|url| url.trim().trim_end_matches('/').to_owned())
                    .filter(|url| !url.is_empty()),
            ),
            http_listen,
            server_id,
            cloudflare: cloudflare::Cloudflare::default(),
            events: crate::routines::events::Hub::default(),
            listeners: crate::routines::listeners::Hub::default(),
            subagents,
            agents: agents::Agents::default(),
            shares: Arc::new(shares),
            instance,
            watchers: crate::memory::watchers::Hub::default(),
            credential_key,
            vault,
            memory_model,
            background_models,
            captures: PerChat::default(),
            compactions: PerChat::default(),
            pictures: Pictures::default(),
            resuming: Default::default(),
            failed_member_wipes: Mutex::default(),
        })
    }

    /// A picture for a card of `title`, whose page is `url`.
    pub(crate) async fn find_picture(&self, user: &User, title: &str, url: &str) -> Option<String> {
        let web = self.web_access(user).await;
        self.pictures.find(title, url, web.search.as_deref()).await
    }

    /// What `user`'s turns reach the web with: their own Firecrawl key, or else
    /// the server's when they may use it.
    pub(crate) async fn web_access(&self, user: &User) -> WebAccess {
        let Ok(personal) = user.firecrawl().await else {
            return WebAccess::default();
        };

        if let Some(search) = personal {
            return WebAccess {
                key: Some(search.key().clone()),
                search: Some(search),
            };
        }

        if !user.may_use(SharedUse::WebSearch) {
            return WebAccess {
                search: None,
                key: None,
            };
        }

        WebAccess {
            search: self.search(),
            key: self.firecrawl_key(),
        }
    }

    /// The server's Firecrawl search tool, if configured.
    fn search(&self) -> Option<Arc<SearchTool>> {
        self.tools
            .search
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The server's Firecrawl API key, if configured.
    fn firecrawl_key(&self) -> Option<SecretString> {
        self.tools
            .firecrawl_key
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether the server has a Firecrawl key `user` may use without their own.
    pub(crate) fn has_firecrawl_key(&self, user: &User) -> bool {
        self.firecrawl_key().is_some() && user.may_use(SharedUse::WebSearch)
    }

    /// The page of `user`'s `chat` in the server's browser. Members get none: Chrome runs beside
    /// everything else on the server, so its pages could reach the server's files and ports.
    pub(crate) fn browser_of(&self, user: &User, chat: &str) -> Option<Arc<Browser>> {
        match user.is_member() {
            true => None,
            false => self.browsers.of(user.id(), chat),
        }
    }

    /// Loads any saved Kitesurf browser toggle from `server_settings`.
    pub async fn load_kitesurf_browser(&self) -> Result<()> {
        self.browsers
            .init_kitesurf(self.store.kitesurf_browser().await?);
        Ok(())
    }

    /// Whether the assistant's browser on the server connects over CDP to Kitesurf.
    pub(crate) async fn kitesurf_state(
        &self,
        user: &User,
    ) -> Result<crate::protocol::KitesurfState> {
        let can_change = self.is_owner(user).await?;
        let unavailable =
            (!self.browsers.available()).then(|| "This server has no browser.".to_owned());
        Ok(crate::protocol::KitesurfState {
            unavailable,
            can_change,
            enabled: self.browsers.uses_kitesurf(),
        })
    }

    /// Turns Kitesurf CDP on or off for the assistant's browser on the server.
    pub(crate) async fn set_kitesurf(
        &self,
        user: &User,
        enabled: bool,
    ) -> Result<crate::protocol::KitesurfState, crate::protocol::ApiError> {
        if !self.is_owner(user).await? {
            return Err(crate::protocol::ApiError::Unauthorized {});
        }

        if !self.browsers.available() {
            return Err(crate::protocol::ApiError::bad_request(
                "This server has no browser.",
            ));
        }

        self.store.set_kitesurf_browser(enabled, user.id()).await?;
        self.browsers.set_kitesurf(enabled).await;
        Ok(self.kitesurf_state(user).await?)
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

    pub fn shares(&self) -> &Arc<Shares> {
        &self.shares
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

    /// Starts the admin and the members, so their crons and feeds run without a connection.
    /// An account that is neither, such as a removed member's, stays off.
    pub async fn start_users(self: &Arc<Self>) -> Result<()> {
        for account in self.store.accounts().await? {
            if self.may_sign_in(&account.id).await? {
                self.start_user(&account);
            }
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

    /// The user behind `account` to save something for: running when they may use the server,
    /// else without any of their background work.
    pub(crate) async fn unstarted_user(self: &Arc<Self>, account: &Account) -> Result<Arc<User>> {
        Ok(match self.may_sign_in(&account.id).await? {
            true => self.start_user(account),
            false => User::new(account, &self.shared),
        })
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

    /// The model `user`'s jobs of `kind` run on: their pick, else the config's (or
    /// the active ChatGPT default model when running in ChatGPT-only mode).
    pub(crate) fn model_for(&self, user: &str, kind: TurnKind) -> Model {
        self.job_pick(user, kind)
            .filter(|model| self.provider_supports(user, model))
            .unwrap_or_else(|| self.model_without_pick(user, kind))
    }

    /// `configured`, unless `user` cannot run on it and their model for `kind` takes over.
    pub(crate) fn runnable(&self, user: &str, configured: &Model, kind: TurnKind) -> Model {
        match self.provider_supports(user, configured) {
            true => configured.clone(),
            false => self.model_for(user, kind),
        }
    }

    /// The assistant's model settings on the model and thinking level jobs of `kind`
    /// run on, with its routing.
    pub(crate) fn llm_for(&self, user: &str, kind: TurnKind) -> AgentLlmConfig {
        let mut llm = self.llm.clone();
        llm.reasoning = self.thinking_for(user, kind);
        let model = self.model_for(user, kind);
        llm.provider_preferences = self.routing_for(&model);
        llm.model = model;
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

    /// How long the model reasons on a job of `kind`: the owner's pick, else the
    /// config's, such as the `[voice] turn_thinking` for a voice turn.
    pub(crate) fn thinking_for(&self, user: &str, kind: TurnKind) -> ReasoningLevel {
        self.thinking_pick(user, kind)
            .unwrap_or_else(|| self.config_thinking(kind))
    }

    /// The image describer: the configured vision model, or `own` when it sees images.
    fn describer(&self, user: &User, own: &Model, sees_images: bool) -> Option<Describer> {
        let model = self
            .vision_model
            .clone()
            .filter(|model| self.provider_supports(user.id(), model))
            .or_else(|| sees_images.then(|| own.clone()))?;
        Some(Describer {
            provider: self.provider.clone(),
            model,
            user: user.id().to_owned(),
        })
    }

    /// Vision model access for `image_locate` in a chat turn.
    pub(crate) fn vision_context(
        self: &Arc<Self>,
        user: &User,
        kind: TurnKind,
        turn_model: &Model,
    ) -> crate::tools::media::VisionContext {
        let work = crate::agent::metering::Work {
            job: Some(kind.into()),
            agent: Some(AgentName::ChatTurn),
        };
        let provider = Arc::new(crate::agent::metering::ForJob::new(
            self.provider.clone(),
            work,
            user.id(),
        ));
        crate::tools::media::VisionContext {
            provider,
            app: Some(self.clone()),
            vision_model: self.vision_model.clone(),
            turn_model: Some(turn_model.clone()),
            fallback_models: self.models.all().cloned().collect(),
        }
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

    /// Sets server-wide `[memory]` defaults for accounts that have not saved runtime settings yet.
    pub fn set_memory_defaults(&self, defaults: MemoryDefaultsConfig) {
        *crate::write(&self.shared.memory_defaults) = defaults;
    }

    /// [`App::compact_if_over`] in the background, after a turn. `keeps_memory` is false
    /// for a turn the memory keeper must not read.
    pub(super) fn compact_after_turn(
        self: &Arc<Self>,
        user: &Arc<User>,
        chat: Uuid,
        model: Model,
        keeps_memory: bool,
    ) {
        let (app, user) = (self.clone(), user.clone());
        tokio::spawn(async move {
            if keeps_memory {
                app.compact_if_over(&user, chat, &model).await;
            } else {
                let session = SessionRef {
                    user: user.id().to_owned(),
                    id: chat,
                };
                app.compact_read(&session, &model).await;
            }
        });
    }

    /// Compacts `user`'s chat `chat` when its last prompt is over their limit on `model`,
    /// the memory keeper first reading the turns it has not. Returns whether it compacted.
    pub(crate) async fn compact_if_over(
        self: &Arc<Self>,
        user: &Arc<User>,
        chat: Uuid,
        model: &Model,
    ) -> bool {
        let session = SessionRef {
            user: user.id().to_owned(),
            id: chat,
        };

        if self.over_limit(&session, model).await.is_none() {
            return false;
        }

        match compaction::waits_for_keeper(&self.store, &session).await {
            Ok(true) => self.catch_up_keeper(user, &session).await,
            Ok(false) => {}
            Err(error) => {
                log::warn!("unable to check what the memory keeper read: {error:#}; session={chat}")
            }
        }

        self.compact_read(&session, model).await
    }

    /// Compacts `session` if it is over its limit and the memory keeper has read it.
    async fn compact_read(self: &Arc<Self>, session: &SessionRef, model: &Model) -> bool {
        let chat = session.id;
        let (app, session, model) = (self.clone(), session.clone(), model.clone());
        let compacting = async move { app.compact_now(&session, &model).await }.boxed();
        self.compactions.run(chat, carry_metering(compacting)).await
    }

    async fn compact_now(&self, session: &SessionRef, model: &Model) -> bool {
        // Read once it is its turn: the compaction before this one resets the count.
        let Some(limit) = self.over_limit(session, model).await else {
            return false;
        };
        let summary = self.model_for(&session.user, TurnKind::Helpers);
        let compacting = compaction::compact_session(
            &self.store,
            self.provider.as_ref(),
            &summary,
            session,
            limit,
        );
        for_job(TurnKind::Helpers.into(), compacting).await
    }

    /// The limit `session`'s last prompt is at or over, unless auto-compact is off.
    async fn over_limit(&self, session: &SessionRef, model: &Model) -> Option<u32> {
        let read = async {
            anyhow::Ok((
                self.store.compaction_settings(&session.user).await?,
                self.store.context_tokens(session.id).await?,
            ))
        };
        let (settings, tokens) = match read.await {
            Ok(read) => read,
            Err(error) => {
                log::warn!(
                    "reading what compaction needs failed: {error:#}; session={}",
                    session.id
                );
                return None;
            }
        };
        let window = self.provider.context_window(model).await;

        compaction::compact_at(window, &settings).filter(|&limit| tokens >= Some(limit))
    }

    /// Retitles, one time each, sessions that have gone quiet.
    pub async fn retitle_idle_sessions(&self) {
        let retitling = titles::retitle_idle(self);
        let retitling = as_agent(AgentName::ChatTitler, retitling);
        let retitled = for_job(TurnKind::Helpers.into(), retitling).await;

        for session in retitled {
            let _ = self
                .notifications
                .send(UserNotice::changed(&session.user, ""));
        }
    }

    /// Names the routines waiting for a name from their task.
    pub async fn name_routines(&self) {
        let naming = titles::name_pending_routines(self);
        let naming = as_agent(AgentName::ChatTitler, naming);
        let named = for_job(TurnKind::Helpers.into(), naming).await;

        if named > 0 {
            log::info!("named routines from their task; count={named}");
        }
    }

    /// A new name for a routine that does `task`, made for `user` to pick; nothing is saved.
    pub(crate) async fn suggest_routine_name(&self, user: &str, task: &str) -> Result<String> {
        let llm = self.llm_for(user, TurnKind::Helpers);
        let generator = self.generator_on(user, &llm);
        let naming = for_job(
            TurnKind::Helpers.into(),
            titles::name_routine(&generator, task),
        );
        as_agent(AgentName::ChatTitler, naming).await
    }

    /// The decision model, when the server has an OpenRouter or Google key.
    pub fn decision(&self) -> Option<Arc<DecisionTool>> {
        self.tools
            .decision
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Summarizes each session on the helpers model (the owner's pick or server default).
    fn summarizer(&self) -> Summarizer<'_> {
        Summarizer {
            provider: self.provider.as_ref(),
            models: &self.models,
            default: &self.llm.model,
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

    /// The model settings of background memory passes nobody waits on: the owner's
    /// Background pick, else the config's `memory_model`.
    pub(crate) fn background_llm(&self, user: &str) -> AgentLlmConfig {
        self.llm_for(user, TurnKind::Background)
    }
}
