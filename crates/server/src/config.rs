//! The server's TOML config and its keys on disk.

use std::{
    collections::HashMap,
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    path::PathBuf,
    time::Duration,
};

use crate::{
    account::instance::InstanceConfig,
    memory::watchers::WatchersConfig,
    routines::events::EventsConfig,
    store::{
        DEFAULT_HONCHO_BASE_URL, DEFAULT_HONCHO_MAX_COSINE_DISTANCE, DEFAULT_HONCHO_SAVE_MESSAGES,
        DEFAULT_HONCHO_TIMEOUT_MS, DEFAULT_HONCHO_WORKSPACE_PREFIX, MemoryBackendRow,
        validate_honcho_base_url, validate_honcho_max_cosine_distance, validate_honcho_timeout_ms,
        validate_honcho_workspace_prefix,
    },
    tools::server_shell,
    voice::{VoiceConfig, realtime::LiveConfig},
};
use anyhow::{Context, Result};
use flashmind::types::{Model, ProviderPreferences, ProviderSort, Quantization, ReasoningLevel};
use iroh::{EndpointId, SecretKey};
use secrecy::SecretString;
use serde::{Deserialize, de::IgnoredAny};

/// The folder dashboards keep theirs in.
const DASHBOARDS: &str = "dashboards";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub secret_key: Option<PathBuf>,
    /// Whether apps also reach the server over iroh, by the endpoint id of
    /// `secret_key`, with no address of the server's to open. On unless set
    /// to false; the HTTP listener serves either way.
    #[serde(default = "default_iroh")]
    pub iroh: bool,
    /// The UDP port iroh binds: a free one unset.
    pub port: Option<u16>,
    /// Where the apps' plain HTTP listens, for Cloudflare or another proxy in
    /// front that holds TLS: `127.0.0.1:SERVER_HTTP_PORT` unset.
    pub http_listen: Option<SocketAddr>,
    /// The public base URL or custom domain that reaches this server's HTTP
    /// listener, such as `https://hooks.example.com`, used to build inbound
    /// webhook URLs and share links. Share links need `https://`.
    pub public_url: Option<String>,
    /// Folder containing the built web app bundle to serve at `/` alongside
    /// `/v1/*`. Unset disables web UI serving.
    pub web_dir: Option<PathBuf>,
    /// Postgres connection string. Falls back to `DATABASE_URL`.
    pub database_url: Option<SecretString>,
    /// Default chat model; falls back to `openrouter:openai/gpt-6.3-astra`
    /// (or the first available ChatGPT model when running with ChatGPT OAuth only).
    #[serde(default = "default_model")]
    pub model: String,
    /// Other models the server knows, besides `model`, kept for legacy bots and
    /// compacting older chats.
    #[serde(default)]
    pub model_choices: Vec<Model>,
    /// Removed Auto routing table, kept so old configs load.
    #[serde(default, rename = "auto_models")]
    _auto_models: Option<IgnoredAny>,
    /// Decision model used for gates, memory scoring, filing and feeds unless
    /// the owner picks another: an OpenRouter id, by default
    /// `google/gemini-decision-2`, or `google:<model>` for Google with `google_key`.
    #[serde(default)]
    pub decision_model: Option<String>,
    /// Removed per-prompt agents, kept so old configs load.
    #[serde(default, rename = "agents")]
    _agents: Option<IgnoredAny>,
    /// Removed admin list, kept so old configs load.
    #[serde(default, rename = "admins")]
    _admins: Option<IgnoredAny>,
    /// Describes images for models without vision; defaults to `model` when it sees images.
    pub vision_model: Option<String>,
    /// Removed, kept so old configs load.
    #[serde(default, rename = "compaction_model")]
    _compaction_model: Option<IgnoredAny>,
    /// How much the assistant thinks before answering: off, low, medium or high.
    #[serde(default = "default_reasoning")]
    pub reasoning: ReasoningLevel,
    /// OpenRouter provider routing. Replaces the default entirely when set.
    #[serde(default = "default_routing")]
    pub routing: ProviderPreferences,
    /// Endpoints OpenRouter tries first for a model, such as `["openai/flex"]`.
    #[serde(default)]
    pub provider_order: HashMap<Model, Vec<String>>,
    /// Precisions a model may run at, such as `["fp8", "bf16"]`, in place
    /// of the routing's own list for that model.
    #[serde(default)]
    pub provider_quantizations: HashMap<Model, Vec<Quantization>>,
    pub provider_key: Option<String>,
    pub firecrawl_key: Option<String>,
    /// OpenAI key for memory embeddings with OpenAI's models. Without it they
    /// go through OpenRouter.
    pub openai_key: Option<String>,
    /// Gemini API key, such as one paid from Google AI Pro credits. Serves
    /// decisions and Gemini memory embeddings only, never chat.
    #[serde(default)]
    pub google_key: Option<SecretString>,
    /// The OpenRouter id of the model memories are embedded with, unless a
    /// user picks another: `google/gemini-embedding-2` when unset, or
    /// `openai/text-embedding-3-small` with only an `openai_key`.
    #[serde(default)]
    pub embedding_model: Option<String>,
    /// Removed server-wide Composio key (each user configures their own), kept so old configs load.
    #[serde(default, rename = "composio_key")]
    _composio_key: Option<IgnoredAny>,
    /// Mistral key for live transcription.
    pub mistral_key: Option<SecretString>,
    /// ElevenLabs key for live transcription, used before Mistral when set.
    pub elevenlabs_key: Option<SecretString>,
    /// Where Composio sends the browser after an app connects.
    pub composio_callback_url: Option<String>,
    /// Where the daily log files and the cron log go. Defaults to `logs`.
    pub log_dir: Option<PathBuf>,
    /// Unused, kept so old configs load.
    pub sandbox_dir: Option<PathBuf>,
    /// Firebase service account key file, for phones not on their events stream.
    pub fcm_credentials: Option<PathBuf>,
    /// APNs key, for iPhones not on their events stream.
    pub apns: Option<ApnsConfig>,
    /// Speech and transcription models for voice notes.
    #[serde(default)]
    pub voice: VoiceConfig,
    /// Optional realtime live engines, such as OpenAI Realtime.
    #[serde(default)]
    pub live: LiveConfig,
    /// The model account events are triaged on.
    #[serde(default)]
    pub events: EventsConfig,
    /// The model the memory keeper reads each finished turn on; a cheap fast one fits.
    #[serde(default = "default_memory_model")]
    pub memory_model: RoleModel,
    /// How long a stopping server lets running turns and routines finish
    /// before it cuts them off, in seconds. Keep the container's stop grace
    /// period above it.
    #[serde(default = "default_drain_secs")]
    pub drain_secs: u64,
    /// The owner and the name of this server (see `crate::account::instance`).
    /// Every server has one owner; without the table the first app to connect
    /// owns it.
    #[serde(default)]
    pub instance: InstanceConfig,
    /// Removed hosted sign-in through a website, kept so old configs load:
    /// `main` warns when it is set.
    #[serde(default, rename = "login")]
    login: Option<IgnoredAny>,
    /// The agents that read finished chats.
    #[serde(default)]
    pub watchers: WatchersConfig,
    /// Where problem reports are kept, and who may send them.
    #[serde(default)]
    pub reports: ReportsConfig,
    /// Server-wide Honcho connection defaults for users who opt into Honcho at runtime.
    #[serde(default)]
    pub memory: MemoryDefaultsConfig,
}

/// Optional `[memory]` server defaults for per-user runtime Honcho configuration.
/// Every account starts on `native` until that user opts into `honcho` at runtime.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MemoryDefaultsConfig {
    /// Default Honcho v3 API origin (`https://api.honcho.dev` when omitted).
    pub honcho_base_url: String,
    /// Default Honcho workspace prefix (`thingy` when omitted).
    pub honcho_workspace_prefix: String,
    /// Default turn message sync flag (`true` when omitted).
    pub honcho_save_messages: bool,
    /// Default Honcho per-request HTTP timeout in milliseconds (`5000` when omitted).
    pub honcho_timeout_ms: u32,
    /// Default Honcho conclusion search maximum cosine distance (`0.65` when omitted).
    pub honcho_max_cosine_distance: f64,
    /// The Hindsight server beside this one. Users can pick Hindsight only when it is set.
    pub hindsight: Option<HindsightServerConfig>,
}

/// `[memory.hindsight]`. The key keeps other things on the network out of every user's bank.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HindsightServerConfig {
    /// Such as `http://hindsight:8888`.
    pub url: String,
    /// The same value as Hindsight's `HINDSIGHT_API_TENANT_API_KEY`.
    pub api_key: crate::protocol::SecretText,
}

impl Default for MemoryDefaultsConfig {
    fn default() -> Self {
        Self {
            honcho_base_url: DEFAULT_HONCHO_BASE_URL.to_owned(),
            honcho_workspace_prefix: DEFAULT_HONCHO_WORKSPACE_PREFIX.to_owned(),
            honcho_save_messages: DEFAULT_HONCHO_SAVE_MESSAGES,
            honcho_timeout_ms: DEFAULT_HONCHO_TIMEOUT_MS,
            honcho_max_cosine_distance: DEFAULT_HONCHO_MAX_COSINE_DISTANCE,
            hindsight: None,
        }
    }
}

impl MemoryDefaultsConfig {
    /// Validates and normalizes every field at startup.
    pub fn validate(&mut self) -> Result<()> {
        self.honcho_base_url =
            validate_honcho_base_url(&self.honcho_base_url).context("[memory].honcho_base_url")?;
        self.honcho_workspace_prefix =
            validate_honcho_workspace_prefix(&self.honcho_workspace_prefix)
                .context("[memory].honcho_workspace_prefix")?;
        self.honcho_timeout_ms = validate_honcho_timeout_ms(self.honcho_timeout_ms)
            .context("[memory].honcho_timeout_ms")?;
        self.honcho_max_cosine_distance =
            validate_honcho_max_cosine_distance(self.honcho_max_cosine_distance)
                .context("[memory].honcho_max_cosine_distance")?;

        if let Some(hindsight) = &self.hindsight {
            let parsed = reqwest::Url::parse(&hindsight.url).context("[memory.hindsight].url")?;
            anyhow::ensure!(
                matches!(parsed.scheme(), "http" | "https") && parsed.host().is_some(),
                "[memory.hindsight].url must be an http:// or https:// URL"
            );
            anyhow::ensure!(
                !hindsight.api_key.expose().trim().is_empty(),
                "[memory.hindsight].api_key must not be empty"
            );
        }

        Ok(())
    }

    /// Initial row for a user who has not saved runtime memory backend settings yet.
    pub fn default_row(&self) -> MemoryBackendRow {
        MemoryBackendRow {
            backend: crate::protocol::MemoryBackendKind::Native,
            honcho_base_url: self.honcho_base_url.clone(),
            honcho_workspace_prefix: self.honcho_workspace_prefix.clone(),
            honcho_save_messages: self.honcho_save_messages,
            honcho_timeout_ms: self.honcho_timeout_ms,
            honcho_max_cosine_distance: self.honcho_max_cosine_distance,
            honcho_targets: Vec::new(),
            hindsight_used: false,
        }
    }
}

/// The config's `[reports]`. With neither `r2` nor `folder` the route
/// refuses every report; `r2` wins when both are set.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReportsConfig {
    /// A local folder to keep reports in, for dev and tests.
    pub folder: Option<PathBuf>,
    pub r2: Option<R2Config>,
    pub per_key_per_day: u32,
    pub blocked_keys: Vec<EndpointId>,
    pub blocked_ips: Vec<IpAddr>,
}

impl Default for ReportsConfig {
    fn default() -> Self {
        Self {
            folder: None,
            r2: None,
            per_key_per_day: 20,
            blocked_keys: Vec::new(),
            blocked_ips: Vec::new(),
        }
    }
}

/// The private R2 bucket reports go to.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct R2Config {
    pub account_id: String,
    pub bucket: String,
    pub access_key_id: SecretString,
    pub secret_access_key: SecretString,
}

/// A model and how long it thinks, for one role.
#[derive(Debug, Clone, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleModel {
    pub model: Model,
    #[serde(default = "default_thinking")]
    pub thinking: ReasoningLevel,
}

fn default_model() -> String {
    "openrouter:openai/gpt-6.3-astra".to_owned()
}

fn default_memory_model() -> RoleModel {
    RoleModel {
        model: Model {
            provider: flashmind::types::Provider::OpenRouter,
            model: flashmind::types::AliasedModel {
                name: "anthropic/claude-haiku-5.5".to_owned(),
                real_name: None,
            },
        },
        thinking: ReasoningLevel::Off,
    }
}

fn default_thinking() -> ReasoningLevel {
    ReasoningLevel::Medium
}

/// A token-based APNs key from the Apple Developer account.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApnsConfig {
    /// The `.p8` key file.
    pub key_file: PathBuf,
    pub key_id: String,
    pub team_id: String,
    /// The app's bundle id.
    pub topic: String,
}

impl Config {
    /// `routing` with the configured order and precisions, for each model
    /// that has either.
    pub fn model_routing(&self) -> HashMap<Model, ProviderPreferences> {
        self.provider_order
            .keys()
            .chain(self.provider_quantizations.keys())
            .map(|model| {
                let mut routing = self.routing.clone();

                if let Some(order) = self.provider_order.get(model) {
                    routing.order = order.clone();
                }

                if let Some(quantizations) = self.provider_quantizations.get(model) {
                    routing.quantizations = quantizations.clone();
                }

                (model.clone(), routing)
            })
            .collect()
    }

    /// How long a stopping server lets running turns finish.
    pub fn drain(&self) -> Duration {
        Duration::from_secs(self.drain_secs)
    }

    pub fn log_dir(&self) -> PathBuf {
        self.log_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from("logs"))
    }

    /// Where dashboards keep their files: in the workspace commands use when the server has
    /// one, else next to its key.
    pub fn dashboards_dir(&self) -> PathBuf {
        if server_shell::available() {
            return Path::new(server_shell::WORKSPACE).join(DASHBOARDS);
        }

        self.secret_key
            .as_deref()
            .and_then(Path::parent)
            .unwrap_or(Path::new(""))
            .join(DASHBOARDS)
    }

    /// Where the apps' HTTP listens.
    pub fn http_listen(&self) -> SocketAddr {
        self.http_listen.unwrap_or(SocketAddr::from((
            Ipv4Addr::LOCALHOST,
            thingy_proto::http::SERVER_HTTP_PORT,
        )))
    }

    /// Whether the config still has the removed `[login]` table.
    pub fn has_login(&self) -> bool {
        self.login.is_some()
    }

    /// The config in the file at `path`, with the environment over it.
    pub fn read(path: &Path) -> Result<Self> {
        let text =
            fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;

        toml::from_str::<Self>(&text)
            .with_context(|| format!("reading {}", path.display()))?
            .with_env(|name| env::var(name).ok())
    }

    /// Settings from the environment, over the file's: `THINGY_SECRET_KEY`
    /// is the key file's path. It lets one shared config serve many servers,
    /// each with its own key. `THINGY_INSTANCE` once turned on single-owner
    /// mode; every server is single-owner now, so it is only checked.
    pub fn with_env(mut self, var: impl Fn(&str) -> Option<String>) -> Result<Self> {
        if let Some(path) = var("THINGY_SECRET_KEY").filter(|path| !path.is_empty()) {
            self.secret_key = Some(PathBuf::from(path));
        }

        if let Some(path) = var("THINGY_WEB_DIR").filter(|path| !path.is_empty()) {
            self.web_dir = Some(PathBuf::from(path));
        }

        match var("THINGY_INSTANCE").as_deref() {
            None | Some("") | Some("true") => {}
            Some("false") => log::warn!(
                "THINGY_INSTANCE=false no longer does anything: every server has one owner"
            ),
            Some(other) => anyhow::bail!("THINGY_INSTANCE is {other:?}: set it to true or false"),
        }

        self.memory.validate()?;

        Ok(self)
    }

    /// The Postgres connection string from the config or `DATABASE_URL`.
    pub fn database_url(&self) -> Result<SecretString> {
        if let Some(url) = &self.database_url {
            return Ok(url.clone());
        }

        env::var("DATABASE_URL")
            .map(SecretString::from)
            .context("set database_url in the config or DATABASE_URL")
    }
}

fn default_iroh() -> bool {
    true
}

fn default_drain_secs() -> u64 {
    600
}

fn default_reasoning() -> ReasoningLevel {
    ReasoningLevel::Low
}

/// Fastest zero-data-retention provider serving at least fp8.
fn default_routing() -> ProviderPreferences {
    ProviderPreferences {
        data_collection: Some("deny".into()),
        zdr: Some(true),
        quantizations: vec![
            Quantization::Fp8,
            Quantization::Fp16,
            Quantization::Bf16,
            Quantization::Fp32,
            Quantization::Other("unknown".into()),
        ],
        sort: Some(ProviderSort::Throughput),
        ..Default::default()
    }
}

pub fn ensure_parent_dir(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }

    Ok(())
}

pub fn load_secret_key(path: Option<&Path>) -> Result<SecretKey> {
    let Some(path) = path else {
        return Ok(SecretKey::generate());
    };

    match fs::read_to_string(path) {
        Ok(data) => Ok(data.trim().parse::<SecretKey>()?),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let key = SecretKey::generate();
            ensure_parent_dir(path)?;
            let hex: String = key.to_bytes().iter().map(|b| format!("{b:02x}")).collect();
            // Only the server's user may read the key.
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)
                .with_context(|| format!("writing {}", path.display()))?
                .write_all(hex.as_bytes())?;
            log::info!("generated new secret key at {}", path.display());
            Ok(key)
        }
        Err(err) => Err(err).context("reading secret key"),
    }
}
