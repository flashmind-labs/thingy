//! The account: models and agents, devices and invites.

use crate::ReasoningLevel;
use std::time::SystemTime;

/// The longest custom instructions the server takes, in bytes of UTF-8.
pub const MAX_CUSTOM_INSTRUCTIONS_BYTES: usize = 16 * 1024;

ffi_structs! {
    /// The models the caller can pick from and the one their turns use.
    pub struct Models {
        /// Empty on servers from before every user could pick.
        pub choices: Vec<ModelChoice>,
        /// The `id` of the model the caller's turns use.
        pub selected: String,
        /// How long the model reasons on the caller's turns. Defaults so a
        /// phone's cached `Models` from before this field still decodes.
        #[serde(default)]
        pub thinking: ReasoningLevel,
        /// Jev picks the model and thinking of each of the caller's prompts.
        #[serde(default)]
        pub auto: bool,
        /// The server has models for Auto to pick from.
        #[serde(default)]
        pub auto_available: bool,
    }

    /// Whether agents are on for everyone, and the agents Jev picks from.
    pub struct Agents {
        pub enabled: bool,
        /// General first. Empty when the server has no agents set up, and then
        /// they cannot be turned on.
        pub agents: Vec<AgentInfo>,
    }

    /// An agent: a system prompt, a model and a thinking level for one kind of task.
    pub struct AgentInfo {
        /// Such as `getting_around`.
        pub id: String,
        pub name: String,
        /// What it handles.
        pub when: String,
        /// A `ModelChoice::id`.
        pub model: String,
        /// The least it thinks.
        pub thinking: ReasoningLevel,
    }

    /// The model and thinking Jev picked for a prompt.
    pub struct AutoPick {
        /// A `ModelChoice::id`.
        pub model: String,
        pub thinking: ReasoningLevel,
    }

    pub struct ModelChoice {
        /// The model as the server names it, for example `openrouter:openai/gpt-6-luna`.
        pub id: String,
        pub name: String,
        /// USD per million input tokens, when the provider lists it.
        pub input_price: Option<f64>,
        /// USD per million output tokens, when the provider lists it.
        pub output_price: Option<f64>,
        pub sees_images: bool,
        /// The server's default model.
        pub default: bool,
    }
}

/// The jobs a model does: typed chats, spoken turns and the work beside them.
/// Servers from before a job answer `BadRequest` when it is picked.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ModelUse {
    /// Typed messages.
    Chat,
    /// Live mode and voice drive.
    Voice,
    /// The memory keeper.
    Background,
    /// Agents a turn starts with `spawn_agent`.
    SubAgents,
    /// Scheduled and event-triggered turns.
    Routines,
    /// Sorting new events from connected apps.
    EventTriage,
    /// The chat review that writes and updates skills.
    SkillReviewer,
    /// The chat review that notes what Thingy could do better.
    ImprovementReviewer,
    /// Chat titles, starter suggestions, follow-up checks and compaction
    /// summaries.
    Helpers,
    /// Fast decision model for reply gates, memory scoring, filing and feeds.
    Decisions,
    /// A use this app does not know.
    #[serde(other)]
    Unknown,
}

/// Which chat a webhook that runs no model posts its calls to.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum WebhookPost {
    /// A new chat for each call.
    NewChat,
    /// One chat for every call, `WebhookInfo::chat_id`.
    SameChat,
    /// A way this app does not know.
    #[serde(other)]
    Unknown,
}

/// What came of a call of a webhook.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum WebhookCallOutcome {
    /// Thingy took the event.
    Accepted,
    /// Refused: its signature or secret was missing or wrong.
    BadSignature,
    /// Refused: the webhook was switched off.
    Off,
    /// Taken, but Thingy did not start on it: its chat was busy, or something broke.
    Failed,
    /// An outcome this app does not know.
    #[serde(other)]
    Unknown,
}

/// How closely a memory must match a message before Thingy includes it on its
/// own in a turn or draft preview. Explicit `memory` tool searches still run.
#[derive(
    Debug,
    Default,
    Clone,
    Copy,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::AsRefStr,
    strum::Display,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum RecallSensitivity {
    /// No automatic recall into prompts or draft previews.
    Off,
    /// Only strong direct matches.
    Strict,
    /// Direct matches above the balanced cut.
    #[default]
    Balanced,
    /// Wider recall, closer to the lower floor.
    Broad,
    /// A level this app does not know.
    #[serde(other)]
    Unknown,
}

ffi_structs! {
    /// The models the assistant runs on, and whether the caller, its owner,
    /// may change them.
    pub struct OwnerModels {
        /// Only the assistant's owner may pick its models.
        pub can_change: bool,
        pub chat: ModelSetting,
        pub voice: ModelSetting,
        /// The model work beside the chats runs on; `None` from a server
        /// from before it.
        #[serde(default)]
        pub background: Option<ModelSetting>,
        /// OpenRouter ids worth trying, fastest first.
        pub suggested: Vec<String>,
        /// Every job the owner may pick a model for, in the order Settings
        /// lists them; empty from a server from before per-job picks.
        #[serde(default)]
        pub jobs: Vec<JobModel>,
    }

    /// The model one job runs on, and the job it follows with no pick.
    pub struct JobModel {
        pub job: ModelUse,
        /// The job whose model it runs on while the owner picked none of its
        /// own; `None` for one that runs on the server's own.
        #[serde(default)]
        pub follows: Option<ModelUse>,
        pub setting: ModelSetting,
    }

    /// The model one kind of turn runs on.
    pub struct ModelSetting {
        /// The OpenRouter id it runs on now, such as `vendor/model`.
        pub model: String,
        /// The server's own pick, used when the owner picked none.
        pub default: String,
        /// The owner picked `model`.
        pub picked: bool,
        /// The thinking level the owner picked; `None` runs at
        /// `default_thinking`, and from a server from before thinking picks.
        #[serde(default)]
        pub thinking: Option<ReasoningLevel>,
        /// The level it thinks at with no pick of its own: the job it
        /// follows, else the server's. `None` from a server from before it.
        #[serde(default)]
        pub default_thinking: Option<ReasoningLevel>,
    }

    /// What is left of the server's OpenRouter balance (in USD), ElevenLabs
    /// character allowance, and connected ChatGPT plan summary. Each amount is
    /// `None` when the server cannot read it, such as with no configured key.
    pub struct Credits {
        /// Left to spend: the account's credits less its usage, or what is
        /// left of the key's own limit when the account cannot be read.
        #[serde(default)]
        pub remaining: Option<f64>,
        /// Spent so far.
        #[serde(default)]
        pub used: Option<f64>,
        /// Bought so far, or the key's limit.
        #[serde(default)]
        pub total: Option<f64>,
        /// What is left of the server's ElevenLabs subscription characters, when configured.
        #[serde(default)]
        pub elevenlabs: Option<ElevenLabsCredits>,
        /// Connected ChatGPT plan info and Thingy's tracked token usage, when connected.
        #[serde(default)]
        pub chatgpt: Option<ChatGptPlanSummary>,
        /// Google AI Studio billing/usage URL, when a Google AI key is configured.
        #[serde(default)]
        pub google_usage_url: Option<String>,
    }

    /// What is left of the server's ElevenLabs subscription characters.
    pub struct ElevenLabsCredits {
        /// Characters used in the current billing window.
        pub used: u64,
        /// Total character allowance for the current billing window.
        pub limit: u64,
        /// Unix epoch seconds when the character allowance next resets.
        #[serde(default)]
        pub resets_at: Option<u64>,
        /// Subscription tier name, such as `starter` or `creator`.
        #[serde(default)]
        pub tier: Option<String>,
    }

    /// Connected ChatGPT plan metadata and Thingy's tracked token usage.
    pub struct ChatGptPlanSummary {
        pub connected: bool,
        #[serde(default)]
        pub email: Option<String>,
        #[serde(default)]
        pub plan: Option<String>,
        pub usage_url: String,
        #[serde(default)]
        pub tokens_today: u64,
        #[serde(default)]
        pub tokens_week: u64,
        #[serde(default)]
        pub calls_today: u32,
        #[serde(default)]
        pub calls_week: u32,
    }

    /// How full a chat's context is, in tokens: what its last prompt took of
    /// the window of the model it last ran on. Each is `None` when unknown,
    /// such as before the first reply or right after the chat was compacted.
    pub struct ContextUsage {
        /// The last prompt's size.
        #[serde(default)]
        pub used: Option<u32>,
        /// The model's context window.
        #[serde(default)]
        pub window: Option<u32>,
        /// The prompt size at which the server compacts the chat; `None`
        /// when unknown or when the caller turned auto-compact off.
        #[serde(default)]
        pub compacts_at: Option<u32>,
        /// The caller turned auto-compact off: the chat is only summarized
        /// when a request no longer fits the window.
        #[serde(default)]
        pub auto_compact_off: bool,
    }

    /// What the server's OpenRouter account and one of the caller's chats
    /// spent, for the credits popover.
    pub struct UsageDetails {
        /// What the server's key spent, in USD.
        pub account: AccountSpend,
        /// The chat's turns, all of them; `None` when no chat was named or
        /// the chat has no counted turn yet.
        #[serde(default)]
        pub chat: Option<UsageTotals>,
        /// Work the server did for the chat besides its turns, such as
        /// compacting it and writing its title; `None` when there was none.
        #[serde(default)]
        pub background: Option<UsageTotals>,
        /// The chat's latest turn on its own.
        #[serde(default)]
        pub last_reply: Option<UsageTotals>,
        /// The upstream providers OpenRouter sent the latest turn's model
        /// calls to, such as `Parasail`, in the order they first served it;
        /// empty when none was recorded.
        #[serde(default)]
        pub served_by: Vec<String>,
        /// The providers that served the chat's background work, first
        /// served first; empty when none was recorded.
        #[serde(default)]
        pub background_served_by: Vec<String>,
        /// The caller's calls over the last 24 hours, chat or not, by
        /// model with the providers that served them: live, background and
        /// embedding calls included.
        #[serde(default)]
        pub served_last_day: Vec<ModelServed>,
    }

    /// The providers that served one model's calls.
    pub struct ModelServed {
        /// The OpenRouter id, such as `vendor/model`.
        pub model: String,
        /// Each provider with its calls, most calls first.
        pub hosts: Vec<HostCalls>,
        pub calls: u32,
        /// The provider that served the latest call.
        #[serde(default)]
        pub last: Option<String>,
    }

    /// How many calls one provider served.
    pub struct HostCalls {
        pub provider: String,
        pub calls: u32,
    }

    /// A secret the user saved for commands, as the apps see it: never its
    /// value, which is write-only.
    pub struct Secret {
        /// Also its environment variable, such as `GITHUB_TOKEN`.
        pub name: String,
        /// Where it may go, such as `api.github.com` or `*.github.com`.
        pub hosts: Vec<String>,
        pub created_at: SystemTime,
        /// When its value or hosts last changed.
        pub updated_at: SystemTime,
        /// The server can no longer open it; the user has to enter it again.
        #[serde(default)]
        pub unreadable: bool,
        /// Where the secret comes from when not saved directly in Thingy, such as `1Password`.
        #[serde(default)]
        pub source: Option<String>,
    }

    /// A host the user allowed a secret for with Always on its card:
    /// commands in any chat, routine or agent use the secret there without
    /// asking.
    pub struct SecretAllow {
        /// The secret's name, such as `GITHUB_TOKEN`.
        pub name: String,
        /// One of the secret's hosts, as written there.
        pub host: String,
        pub created_at: SystemTime,
    }

    /// One configured inbound webhook, as Settings lists it (never its secret).
    pub struct WebhookInfo {
        pub id: String,
        pub name: String,
        /// Full resolved URL using `custom_domain`, server `public_url`, or relative `/webhooks/{token}`.
        pub url: String,
        #[serde(default)]
        pub custom_domain: Option<String>,
        #[serde(default)]
        pub has_secret: bool,
        #[serde(default)]
        pub prompt: Option<String>,
        #[serde(default)]
        pub chat_id: Option<String>,
        #[serde(default)]
        pub bot_id: Option<String>,
        /// `None` when Thingy reads each call and follows up.
        #[serde(default)]
        pub post: Option<WebhookPost>,
        pub enabled: bool,
        #[serde(default)]
        pub last_triggered_at: Option<SystemTime>,
        pub created_at: SystemTime,
        pub updated_at: SystemTime,
    }

    /// One call of a webhook, as its log lists it.
    pub struct WebhookCall {
        /// Rises with each call, to ask for the calls before this one.
        pub id: i64,
        pub at: SystemTime,
        /// The caller's IP address; `None` when the server did not see it.
        pub address: Option<String>,
        /// The caller's `User-Agent`.
        pub agent: Option<String>,
        /// What the caller named the event.
        pub event: Option<String>,
        pub outcome: WebhookCallOutcome,
        /// Clipped request body for accepted calls; `None` for refused calls or older servers.
        #[serde(default)]
        pub payload: Option<String>,
    }

    /// One page of a webhook's log, newest first.
    pub struct WebhookCalls {
        pub calls: Vec<WebhookCall>,
        /// Whether there are older calls.
        pub more: bool,
    }

    /// The server's public URL, local HTTP origin, and the caller's webhooks.
    pub struct WebhooksState {
        #[serde(default)]
        pub public_url: Option<String>,
        #[serde(default)]
        pub http_listen: Option<String>,
        pub webhooks: Vec<WebhookInfo>,
    }

    /// Result of creating a webhook, with the generated secret once when requested.
    pub struct CreatedWebhook {
        pub webhook: WebhookInfo,
        #[serde(default)]
        pub generated_secret: Option<String>,
    }

    /// Every model the server calls for the caller, by use case, and who
    /// served each over the last 24 hours.
    pub struct RoutedModels {
        pub uses: Vec<RoutedModel>,
        pub served: Vec<ModelServed>,
    }

    /// USD the server's OpenRouter key spent, each `None` when OpenRouter
    /// does not say. Days, weeks and months are UTC, as OpenRouter counts them.
    pub struct AccountSpend {
        #[serde(default)]
        pub today: Option<f64>,
        #[serde(default)]
        pub week: Option<f64>,
        #[serde(default)]
        pub month: Option<f64>,
        /// Spent ever: by the account when the key can read it, else by the key.
        #[serde(default)]
        pub total: Option<f64>,
    }

    /// The tokens and cost of a set of model calls.
    #[derive(Default)]
    pub struct UsageTotals {
        /// Model calls.
        pub calls: u32,
        /// Prompt tokens, cached ones included.
        pub input_tokens: u64,
        pub output_tokens: u64,
        /// Prompt tokens read from the provider's cache.
        pub cached_tokens: u64,
        /// Prompt tokens written to the provider's cache.
        #[serde(default)]
        pub cache_write_tokens: u64,
        /// Output tokens spent reasoning, part of `output_tokens`; `None`
        /// when the provider did not report them.
        #[serde(default)]
        pub reasoning_tokens: Option<u64>,
        /// USD, as the provider billed it or from its list prices.
        pub cost: f64,
    }

    /// When the server compacts the caller's chats on its own: once a
    /// prompt reaches `percent` of the model's window or `cap_tokens`,
    /// whichever is lower, but never past the room the model needs to reply.
    #[derive(Eq)]
    pub struct CompactionSettings {
        /// Off: never on its own, only when a request overflows the window.
        pub enabled: bool,
        /// Percent of the model's context window, 50 to 95.
        pub percent: u8,
        /// The most tokens a prompt may reach, whatever the window.
        pub cap_tokens: u32,
    }

    /// The embedding models the caller's memories can be in, which one
    /// they are in, and how a move to another is going.
    pub struct EmbeddingSettings {
        /// Every model the server embeds with, its default first.
        pub models: Vec<EmbeddingModelChoice>,
        /// The model the server uses unless the caller picks one.
        pub default: String,
        /// The caller's pick; `None` follows `default`.
        #[serde(default)]
        pub picked: Option<String>,
        /// The model the caller's memories are in now, which recall reads.
        pub current: String,
        /// The move under way, or stopped by an error; `None` when settled.
        #[serde(default)]
        pub moving: Option<EmbeddingMove>,
    }

    /// One embedding model, as the picker lists it.
    pub struct EmbeddingModelChoice {
        /// The OpenRouter id, such as `vendor/model`.
        pub id: String,
        /// Its name, such as `Gemini Embedding 2`.
        pub label: String,
        /// How many numbers each vector holds.
        pub dimensions: u32,
        /// USD per million input tokens.
        pub usd_per_million: f64,
        /// The server calls its maker with the maker's own key, not OpenRouter.
        #[serde(default)]
        pub direct: bool,
    }

    /// The caller's memories moving to another embedding model. Recall
    /// reads the old model until every memory is in the new one. With the
    /// same model as `EmbeddingSettings::current` they are embedded again.
    pub struct EmbeddingMove {
        /// The model they move to.
        pub to: String,
        /// Memories in the new model so far.
        pub done: u32,
        /// The caller's memories.
        pub total: u32,
        /// Why the move stopped; it waits for `RetryEmbeddingMove` or
        /// `SetEmbeddingModel` back to `current`.
        #[serde(default)]
        pub error: Option<String>,
    }

    /// The OpenRouter models the owner may pick: those that write text and call tools,
    /// plus decision models for `ModelUse::Decisions` and live catalogs/prices for connected media models.
    pub struct OwnerModelChoices {
        /// The suggested ones first, fastest first, then the rest by name.
        pub models: Vec<ModelChoiceInfo>,
        /// OpenRouter decision models (`output_modalities=decisions`), suggested first, after
        /// Google's own as `google:<model>` when the server has a Google key.
        #[serde(default)]
        pub decision_models: Vec<ModelChoiceInfo>,
        /// Live prices for connected image, edit and video models (`service:model`).
        #[serde(default)]
        pub media_prices: Vec<MediaModelPrice>,
        /// Live connected image, edit and video models (`service:model`), newest release first.
        #[serde(default)]
        pub media_models: Vec<ListedMediaModel>,
    }

    /// One connected image or video model for the composer and Image Studio pickers.
    pub struct ListedMediaModel {
        /// Full `service:model` id, such as `openrouter:google/gemini-nano-banana-3`.
        pub id: String,
        /// Short display name, such as `Nano Banana 3`.
        pub label: String,
        /// Human-readable service name, such as `OpenRouter`, `Google AI` or `Venice`.
        pub service: String,
        /// Whether this entry generates images or videos.
        pub kind: MediaModelKind,
        /// Release timestamp in Unix seconds, when reported by the catalog.
        #[serde(default)]
        pub created: Option<i64>,
        /// Whether this model can generate from a text prompt without an input image.
        #[serde(default)]
        pub from_text: bool,
        /// Full `service:model` id to call when editing or animating an attached image, if supported.
        #[serde(default)]
        pub from_image_id: Option<String>,
        /// For video models, the full `service:model` id to call with reference pictures, if it
        /// takes them.
        #[serde(default)]
        pub reference_id: Option<String>,
        /// Maximum reference/input images accepted (`0` when text-only).
        #[serde(default)]
        pub max_images: u32,
        /// For video models, whether the first attached image is sent as `first_frame`.
        #[serde(default)]
        pub uses_first_frame: bool,
        /// Maximum input reference area (`width * height`) accepted by the edit endpoint, when constrained.
        #[serde(default)]
        pub max_input_pixels: Option<u64>,
        /// Minimum input reference edge in pixels required by the edit endpoint, when constrained.
        #[serde(default)]
        pub min_input_edge: Option<u32>,
        /// Required pixel multiple for input width and height (`> 1` when constrained, such as `8` or `16`).
        #[serde(default)]
        pub input_divisor: Option<u32>,
        /// Output resolution tiers accepted by the edit endpoint (such as `["1K", "2K", "4K"]`).
        #[serde(default)]
        pub resolutions: Vec<String>,
        /// Supported aspect ratios for the edit endpoint (such as `["auto", "1:1", "4:3"]`).
        #[serde(default)]
        pub aspect_ratios: Vec<String>,
        /// Native square crop tile sides in pixels supported by the edit endpoint, ascending up to `4096`.
        #[serde(default)]
        pub crop_tiers: Vec<u32>,
    }

    /// What a connected media model (`service:model`) charges per unit.
    pub struct MediaModelPrice {
        /// Full `service:model` id, such as `openrouter:qwen/qwen-image-3`.
        pub id: String,
        /// USD per `unit`.
        pub usd: f64,
        /// What `usd` buys.
        pub unit: MediaPriceUnit,
    }

    /// One OpenRouter model, as the picker lists it.
    pub struct ModelChoiceInfo {
        /// The OpenRouter id, such as `vendor/model`.
        pub id: String,
        /// The listed name, such as `Vendor: Model`.
        pub name: String,
        /// The context window, in tokens.
        pub context_length: Option<u32>,
        /// USD per million input tokens.
        pub input_price: Option<f64>,
        /// USD per million output tokens.
        pub output_price: Option<f64>,
        /// It reads images.
        pub images: bool,
        /// It hears audio.
        pub audio: bool,
        /// Among the recommended ones.
        pub suggested: bool,
        /// How soon a recommended model starts answering, as measured, in milliseconds.
        #[serde(default)]
        pub first_token_ms: Option<u32>,
        /// Whether it can think before answering; `None` when unknown, such
        /// as from a server from before it.
        #[serde(default)]
        pub reasoning: Option<bool>,
    }

    /// The languages the caller speaks to Thingy, which voice transcription
    /// listens for and replies follow.
    pub struct SpeakingLanguages {
        /// The ISO 639-3 codes the caller picked, such as `eng`, first one
        /// first. Empty for automatic: what Thingy remembers about them.
        pub languages: Vec<String>,
        /// The languages automatic hears now, from the caller's memories.
        pub automatic: Vec<LanguageChoice>,
        /// The languages the caller may pick, in the order to show them.
        pub choices: Vec<LanguageChoice>,
    }

    /// A language, as Settings names it.
    pub struct LanguageChoice {
        /// The ISO 639-3 code, such as `eng`.
        pub code: String,
        /// Its English name, such as `English`.
        pub name: String,
    }

    /// How a one-token test of a model went.
    pub struct ModelTest {
        pub ok: bool,
        /// How soon its first words came, in milliseconds.
        pub first_token_ms: Option<u32>,
        /// How long the whole request took, in milliseconds.
        pub total_ms: u32,
        /// Why it failed, in words the owner can act on.
        pub error: Option<String>,
    }
}

ffi_enum! {
    /// What kind of client a key belongs to.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[derive(strum::AsRefStr, strum::IntoStaticStr)]
    #[derive(strum::EnumString)]
    pub enum DeviceKind {
        #[strum(serialize = "phone")]
        0 Phone {}
        #[strum(serialize = "desktop")]
        1 Desktop {}
    }
}

impl Default for DeviceKind {
    fn default() -> Self {
        Self::Phone {}
    }
}

ffi_enum! {
    /// Which app a request comes from.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[derive(strum::AsRefStr, strum::IntoStaticStr, strum::EnumString)]
    #[strum(serialize_all = "lowercase")]
    pub enum Platform {
        0 Android {}
        1 Ios {}
        2 Macos {}
    }
}

ffi_enum! {
    /// The APNs server an iPhone's push token belongs to. Builds run from
    /// Xcode get sandbox tokens; TestFlight and App Store builds production ones.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ApnsEnvironment {
        0 Sandbox {}
        1 Production {}
    }
}

impl Platform {
    /// How the model is told where the user is writing from.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Android {} => "the Android app on their phone",
            Self::Ios {} => "the iOS app on their iPhone",
            Self::Macos {} => "the macOS app on their computer",
        }
    }
}

ffi_structs! {
    /// A key that signs into the account.
    pub struct LinkedDevice {
        /// The device's endpoint id.
        pub id: String,
        pub name: String,
        pub kind: DeviceKind,
        /// The account's own key, which cannot be unlinked.
        pub primary: bool,
        /// The key of the caller.
        pub this_device: bool,
        pub linked_at: SystemTime,
    }

    /// A code that lets another device join the account.
    pub struct DeviceInvite {
        /// Ten letters and digits, as `link::format_join_code` shows them.
        pub code: String,
        /// The code as text for a QR code, as `link::join_uri` makes it.
        pub uri: String,
        pub expires_at: SystemTime,
    }

    /// The device behind an invite, shown before joining.
    pub struct JoinPreview {
        pub name: String,
        pub kind: DeviceKind,
        /// The name the person joins the server under, when the code makes an account of
        /// their own; `None` for one that links a device to the account that showed it.
        #[serde(default)]
        pub member: Option<String>,
    }
}

/// How OpenRouter ranks a model's providers. Its text is OpenRouter's.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum RoutingSort {
    Price,
    Throughput,
    Latency,
    /// A sort this app does not know.
    #[serde(other)]
    Unknown,
}

/// A weight precision OpenRouter can filter a model's providers by. Its
/// text, such as `fp8`, is OpenRouter's.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum RoutingQuantization {
    Int4,
    Int8,
    Fp4,
    Fp6,
    Fp8,
    Fp16,
    Bf16,
    Fp32,
    /// Providers that do not say, and any precision this app does not know.
    #[serde(other)]
    Unknown,
}

/// What the server calls a model for, as Settings > Models > Providers
/// groups them.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum ModelPurpose {
    /// Typed chats, routines and events.
    Chat,
    /// Spoken turns: live mode and voice drive.
    Live,
    /// Work beside the chats, such as the memory keeper or event triage.
    Background,
    /// Embedding memories for recall.
    Embeddings,
    /// A purpose this app does not know.
    #[serde(other)]
    Unknown,
}

wire_structs! {
    /// One use case of a model the server calls for the caller.
    pub struct RoutedModel {
        pub purpose: ModelPurpose,
        /// What the use case is, such as `Chat` or `Memory keeper`.
        pub label: String,
        /// The OpenRouter id, such as `vendor/model`.
        pub model: String,
        /// The model's name, such as `DeepSeek V4.1 Flash`; the id when
        /// the server does not know one.
        pub name: String,
        /// Its calls send tool definitions, so only endpoints that take
        /// them can serve it.
        pub tools: bool,
    }

    /// How the caller's calls to one model pick among OpenRouter's
    /// providers. Unset (`None`, or empty for a list) is OpenRouter's own
    /// default for that key.
    #[serde(default)]
    #[derive(Default)]
    pub struct ProviderRouting {
        /// Only endpoints that keep no prompts. `None` leaves it to the
        /// OpenRouter account's setting.
        pub zdr: Option<bool>,
        /// The weight precisions providers may serve. Empty means any.
        pub quantizations: Vec<RoutingQuantization>,
        /// `None` is OpenRouter's default, which balances price and uptime.
        pub sort: Option<RoutingSort>,
        /// Try other providers when the first ones fail. `None` is
        /// OpenRouter's default, which does.
        pub allow_fallbacks: Option<bool>,
        /// Providers tried first, in this order, by OpenRouter name.
        pub order: Vec<String>,
        /// The only providers allowed. Empty means any.
        pub only: Vec<String>,
        /// Providers never used.
        pub ignore: Vec<String>,
    }

    /// The routing of the caller's chat model, for Settings.
    pub struct ProviderRoutingSettings {
        /// The OpenRouter id of the model it routes, such as `vendor/model`.
        pub model: String,
        /// What calls to it use now: the caller's own, else the server's.
        pub routing: ProviderRouting,
        /// The server's routing for it, which `routing` is until the caller
        /// saves their own.
        pub server: ProviderRouting,
        /// The caller saved their own.
        pub saved: bool,
    }

    /// What the caller asks of every OpenRouter provider, whichever model
    /// runs. ChatGPT plan calls do not go through OpenRouter and ignore it.
    #[derive(Copy, Eq)]
    pub struct ModelPrivacy {
        /// Only endpoints that keep no prompts.
        pub zdr: bool,
        /// Only providers that do not collect prompts, such as for training.
        pub deny_data_collection: bool,
    }

    /// One OpenRouter endpoint serving a model, from its endpoints list.
    pub struct ModelEndpoint {
        /// The provider's name, such as `Parasail`, which routing lists use.
        pub provider: String,
        /// The endpoint's own tag, such as `parasail/fp8`.
        pub tag: String,
        /// The precision it serves at, as OpenRouter writes it, such as
        /// `fp8`, `mxfp4` or `unknown`.
        pub quantization: String,
        /// It takes tool definitions.
        pub tools: bool,
        /// It keeps no prompts, by OpenRouter's zero data retention list;
        /// `None` when that list could not be read.
        pub zdr: Option<bool>,
        /// USD per million input tokens.
        pub input_price: Option<f64>,
        /// USD per million output tokens.
        pub output_price: Option<f64>,
        /// Percent of requests served over the last day.
        pub uptime: Option<f64>,
        pub context_length: Option<u32>,
    }
}

/// Which model provider OAuth flow to connect or disconnect.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ModelProviderAuth {
    ChatGpt,
    OpenRouter,
    /// A person's own Grok subscription.
    Grok,
    #[serde(other)]
    Unknown,
}

/// Where the server's active OpenRouter API key came from.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum OpenRouterAuthSource {
    None,
    Oauth,
    Config,
    #[serde(other)]
    Unknown,
}

wire_structs! {
    /// Connected status of the caller's own plans and the server's OpenRouter.
    pub struct ProviderAuthStatus {
        /// Only the server's owner may connect or disconnect providers.
        pub can_change: bool,
        /// Neither a plan of the caller's own nor OpenRouter is connected yet.
        pub needs_setup: bool,
        /// Whether ChatGPT plan usage is connected via OAuth.
        pub chatgpt_connected: bool,
        /// Signed-in ChatGPT account email, when available.
        #[serde(default)]
        pub chatgpt_email: Option<String>,
        /// Signed-in ChatGPT plan label (such as `plus` or `pro`), when available.
        #[serde(default)]
        pub chatgpt_plan: Option<String>,
        /// URL where the user manages their ChatGPT plan usage.
        pub chatgpt_usage_url: String,
        /// Whether OpenRouter is configured (via OAuth or `config.toml`).
        pub openrouter_connected: bool,
        /// Where the active OpenRouter key came from.
        pub openrouter_source: OpenRouterAuthSource,
        /// Whether vector memory embeddings are active.
        #[serde(default)]
        pub embeddings_enabled: bool,
        /// Whether chat and the other jobs on a chat model may run on OpenRouter;
        /// `None` from a server from before `SetOpenRouterChat`.
        #[serde(default)]
        pub openrouter_chat: Option<bool>,
        /// The services whose chat models the caller may run on the server's own key,
        /// without OpenRouter; `None` from a server that has no such services.
        #[serde(default)]
        pub direct_chat: Option<Vec<ServerServiceKey>>,
        /// The services the owner keeps chats off, whether or not they have a key; `None`
        /// from a server from before `SetDirectChat`.
        #[serde(default)]
        pub direct_chat_off: Option<Vec<ServerServiceKey>>,
        /// Whether image generation and editing may run on OpenRouter; `None` from an older server.
        #[serde(default)]
        pub openrouter_images: Option<bool>,
        /// Whether video generation may run on OpenRouter; `None` from an older server.
        #[serde(default)]
        pub openrouter_video: Option<bool>,
        /// The services the owner keeps image generation and editing off; `None` from an older server.
        #[serde(default)]
        pub images_off: Option<Vec<ServerServiceKey>>,
        /// The services the owner keeps video generation off; `None` from an older server.
        #[serde(default)]
        pub video_off: Option<Vec<ServerServiceKey>>,
        /// Whether the caller may connect ChatGPT for their own chats, as every person may;
        /// `can_change` is about the server's OpenRouter.
        #[serde(default)]
        pub can_connect_chatgpt: bool,
        /// Whether the caller's Grok subscription is connected. `None` from a server from
        /// before Grok.
        #[serde(default)]
        pub grok_connected: Option<bool>,
        /// Signed-in Grok account email, when available.
        #[serde(default)]
        pub grok_email: Option<String>,
    }

    /// The browser authorization URL and state for a desktop OAuth flow.
    pub struct ProviderAuthStart {
        pub auth_url: String,
        pub state: String,
        /// The code to check on the sign-in page, for a sign-in with no redirect back to
        /// the app: it then asks to finish until the status says it is connected.
        #[serde(default)]
        pub user_code: Option<String>,
    }

    /// A domain on the signed-in Cloudflare account.
    pub struct CloudflareZone {
        pub id: String,
        /// Such as `example.com`.
        pub name: String,
    }

    /// The address the server is published at.
    pub struct CloudflareSite {
        pub url: String,
        /// Whether the address reaches this server now.
        pub connected: bool,
        /// Why it does not; `None` while connected.
        #[serde(default)]
        pub problem: Option<String>,
        /// Whether share links can use it. An address from before them lets only
        /// webhooks through, until the owner publishes again.
        #[serde(default)]
        pub share_page: bool,
    }

    /// How the server is published on the owner's Cloudflare domain.
    pub struct CloudflareState {
        /// Why this server cannot publish; `None` when it can.
        #[serde(default)]
        pub unavailable: Option<String>,
        /// Only the server's owner may publish, stop or remove.
        pub can_change: bool,
        /// Whether the owner is signed in, for `zones` and the calls that need it.
        pub signed_in: bool,
        /// The domains to pick from; empty when not signed in, or while published.
        #[serde(default)]
        pub zones: Vec<CloudflareZone>,
        #[serde(default)]
        pub published: Option<CloudflareSite>,
        /// The address whose tunnel and record are still on Cloudflare after a stop.
        #[serde(default)]
        pub leftover: Option<String>,
        /// Whether `RestartCloudflare` can run that tunnel again.
        #[serde(default)]
        pub can_restart: bool,
        /// Whether the assistant may use the sign-in; `None` from servers without
        /// `SetCloudflareAssistant`.
        #[serde(default)]
        pub assistant: Option<bool>,
    }

    /// A DNS record that already has the name.
    pub struct CloudflareRecord {
        /// Such as `CNAME`.
        pub kind: String,
        pub content: String,
    }

    /// What `PublishOnCloudflare` did.
    pub struct CloudflarePublished {
        pub state: CloudflareState,
        /// The records in the way; when not empty, nothing changed.
        #[serde(default)]
        pub in_use: Vec<CloudflareRecord>,
    }

    /// Status of one configurable server API key (never contains the secret).
    pub struct ServerServiceKeyStatus {
        pub service: ServerServiceKey,
        pub configured: bool,
        pub source: ServerKeySource,
        /// Last four characters of the active key, when configured.
        #[serde(default)]
        pub last4: Option<String>,
    }

    /// Configurable server API keys and whether the caller may change them.
    pub struct ServerKeysStatus {
        pub can_change: bool,
        pub keys: Vec<ServerServiceKeyStatus>,
        /// Whether this account can request Kling videos in chat.
        #[serde(default)]
        pub can_use_kling: bool,
    }

    /// Whether the assistant's browser on the server connects over CDP to Kitesurf
    /// (`wss://kitesurf.dev/devtools/browser`) instead of local Chrome.
    pub struct KitesurfState {
        /// Why this server cannot use it; `None` when it has a browser.
        #[serde(default)]
        pub unavailable: Option<String>,
        /// Only the server's owner has the server's browser and may change it.
        pub can_change: bool,
        /// Whether Kitesurf CDP is turned on.
        pub enabled: bool,
    }

    /// The models that hear and speak for the assistant.
    pub struct VoiceModels {
        /// Only the assistant's owner may pick them.
        pub can_change: bool,
        /// Turns speech into words: dictation, live mode and voice messages.
        pub input: VoiceModelSetting,
        /// Reads notices and live replies aloud.
        pub speech: VoiceModelSetting,
        /// The models for `input`, the recommended ones first.
        pub input_choices: Vec<VoiceModelChoice>,
        /// The models for `speech`, the recommended ones first.
        pub speech_choices: Vec<VoiceModelChoice>,
    }

    /// The model one voice job runs on.
    pub struct VoiceModelSetting {
        /// The id of the model it runs on now; empty when the server has none.
        pub model: String,
        /// Its name, such as `Vendor: Model`.
        pub name: String,
        /// The name of the server's own model, used with no pick.
        pub default_name: String,
        /// Whether the owner picked it.
        pub picked: bool,
        /// The voice it speaks with; `None` for `VoiceJob::Input`.
        #[serde(default)]
        pub voice: Option<String>,
    }

    /// One voice model, as the picker lists it.
    pub struct VoiceModelChoice {
        /// What `SetVoiceModel` takes: an OpenRouter id or a live one.
        pub id: String,
        pub name: String,
        /// Shows words as they are said, rather than after each pause.
        pub live: bool,
        pub suggested: bool,
        /// How many languages it knows; `None` when its maker does not say.
        #[serde(default)]
        pub languages: Option<u32>,
        /// Its maker says "over" or "+", so there may be more than `languages`.
        #[serde(default)]
        pub more_languages: bool,
        /// The day it came out, else the day OpenRouter listed it, as Unix seconds.
        #[serde(default)]
        pub released: Option<i64>,
        /// The voices it speaks with; empty for `VoiceJob::Input`.
        #[serde(default)]
        pub voices: Vec<String>,
        /// Why it cannot be picked now; `None` when it can.
        #[serde(default)]
        pub blocked: Option<VoiceModelBlock>,
    }
}

/// What a voice model does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceJob {
    /// Turns speech into words.
    Input,
    /// Reads text aloud.
    Speech,
    /// A job this side does not know.
    #[serde(other)]
    Unknown,
}

/// Why a voice model cannot be picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceModelBlock {
    /// The privacy settings of the server's OpenRouter account leave it no host.
    Privacy,
    /// It needs its maker's API key on the server.
    Key,
    /// A reason this app does not know.
    #[serde(other)]
    Unknown,
}

/// Optional server API keys managed in Settings > Models.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ServerServiceKey {
    Firecrawl,
    ElevenLabs,
    Mistral,
    OpenAi,
    /// A Gemini API key, for decisions, embeddings, pictures and videos.
    Google,
    /// This and the next two make pictures or videos.
    Fal,
    Venice,
    Zai,
    Kling,
    /// Makes 3D models.
    Meshy,
    /// Grok models on an API key: chat, pictures, videos and speech.
    Xai,
    #[serde(other)]
    Unknown,
}

/// Whether a listed media model produces images or videos.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum MediaModelKind {
    Image,
    Video,
    #[serde(other)]
    Unknown,
}

/// What one unit of a media model's price buys.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum MediaPriceUnit {
    Image,
    Megapixel,
    Second,
    MillionTokens,
    #[serde(other)]
    Unknown,
}

impl From<flashmind_types::llm::ImagePriceUnit> for MediaPriceUnit {
    fn from(unit: flashmind_types::llm::ImagePriceUnit) -> Self {
        match unit {
            flashmind_types::llm::ImagePriceUnit::Image => Self::Image,
            flashmind_types::llm::ImagePriceUnit::Megapixel => Self::Megapixel,
        }
    }
}

/// Where a configurable server API key came from.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ServerKeySource {
    None,
    Saved,
    Config,
    #[serde(other)]
    Unknown,
}

/// What the admin can let members do with the server's keys. One key can serve several uses, so
/// each is shared on its own.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum SharedUse {
    /// Searching and reading the web, on Firecrawl.
    WebSearch,
    /// Small yes or no and pick-one judgments, such as sorting events.
    Decisions,
    /// Chats and other work on OpenRouter models.
    ChatModels,
    /// Finding memories and files by meaning.
    MemorySearch,
    /// Dictation, live mode and reading aloud.
    Voice,
    /// Making pictures, videos and 3D models.
    Media,
    #[serde(other)]
    Unknown,
}

wire_structs! {
    /// The people on the server and what they share.
    pub struct ServerPeople {
        /// Whether the caller is the admin, the server's first user.
        pub admin: bool,
        /// Everyone who joined, first to last; empty for a member.
        pub members: Vec<ServerMember>,
        /// Invitations nobody used yet; empty for a member.
        pub invites: Vec<PendingMember>,
        /// Every use the server has a key for; for a member, only the shared ones.
        pub uses: Vec<SharedUseState>,
    }

    /// A person with an account of their own on the server.
    pub struct ServerMember {
        pub id: String,
        pub name: String,
        pub joined_at: SystemTime,
        /// They lost access, and their data is still kept.
        pub removed: bool,
        /// What their calls on the server's keys cost in the last 30 days, in USD.
        pub cost_usd: f64,
    }

    /// An invitation nobody used yet.
    pub struct PendingMember {
        pub id: String,
        pub name: String,
        pub expires_at: SystemTime,
    }

    /// Whether a use of the server's keys is shared.
    pub struct SharedUseState {
        pub shared_use: SharedUse,
        /// The service that does it, such as `Firecrawl`.
        pub service: String,
        pub shared: bool,
    }

    /// A new invitation. The server keeps only a hash of the code, so it is shown once.
    pub struct MemberInvite {
        pub code: String,
        pub expires_at: SystemTime,
    }

    /// The caller's runtime memory backend and Honcho connection settings.
    /// Never carries the API key itself.
    pub struct MemoryBackendSettings {
        pub backend: MemoryBackendKind,
        /// Honcho API origin, such as `https://api.honcho.dev`.
        pub honcho_base_url: String,
        /// Prefix for the caller's Honcho workspace id (`<prefix>-<account-hash>`).
        pub honcho_workspace_prefix: String,
        /// Whether completed chat turns upload redacted messages to Honcho sessions.
        pub honcho_save_messages: bool,
        /// Per-request HTTP timeout for Honcho calls, in milliseconds.
        pub honcho_timeout_ms: u32,
        /// Maximum cosine distance (`0.0..=1.0`) for Honcho conclusion search.
        pub honcho_max_cosine_distance: f64,
        /// Whether the caller has a saved Honcho API key.
        pub honcho_has_key: bool,
        /// Last four characters of the caller's saved Honcho API key, when set.
        #[serde(default)]
        pub honcho_key_last4: Option<String>,
        /// Whether this server has a Hindsight server to offer.
        #[serde(default)]
        pub hindsight_available: bool,
    }

    /// One portable memory record for JSON export, import and backend migration.
    pub struct ExportedMemory {
        pub content: String,
        #[serde(default)]
        pub scope: PortableMemoryScope,
        #[serde(default)]
        pub category: String,
        #[serde(default)]
        pub source: String,
        #[serde(default)]
        pub valid_from: Option<String>,
        #[serde(default)]
        pub valid_until: Option<String>,
        #[serde(default)]
        pub quote: Option<String>,
        #[serde(default)]
        pub at: Option<String>,
        #[serde(default)]
        pub kind: Option<String>,
    }

    /// Portable bundle of active memories exported from the caller's memory backend.
    pub struct MemoryExport {
        pub version: u32,
        pub backend: MemoryBackendKind,
        pub exported_at: String,
        pub memories: Vec<ExportedMemory>,
    }

    /// Summary returned after importing or copying memories into the caller's active memory backend.
    pub struct MemoryImportReport {
        pub imported: u32,
        pub skipped_duplicates: u32,
        /// Memories whose native-only metadata (category, validity dates, quote, kind) is not
        /// stored by the target backend (such as Honcho conclusions).
        #[serde(default)]
        pub omitted_metadata: u32,
    }
}

/// Subject of a portable exported memory.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PortableMemoryScope {
    #[default]
    User,
    Machine {
        id: String,
        #[serde(default)]
        name: Option<String>,
    },
    Project {
        name: String,
    },
    Account {
        app: String,
    },
}

/// Which memory backend stores and recalls a user's memories.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::Display,
    strum::EnumString,
    strum::AsRefStr,
    strum::IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum MemoryBackendKind {
    /// Thingy's built-in Postgres memory store with history, graph and audit.
    #[default]
    Native,
    /// Honcho v3 workspace, peer and conclusion API.
    Honcho,
    /// A Hindsight server the operator runs beside this one.
    Hindsight,
    /// A backend this app does not know.
    #[serde(other)]
    #[strum(disabled)]
    Unknown,
}
