//! The models the owner picks for each of the assistant's jobs, over the config's.
//! Kept in `server_settings`, so a pick outlives restarts and the read-only config.

use crate::app::{
    App, TurnKind,
    run::{failure_message, provider_status},
};
use crate::{
    account::user::User,
    agent::{
        decision::{DecisionModel, GOOGLE_DECISION_MODEL, NotADecisionModel},
        direct::DirectService,
        metering::billed_to,
        models::per_million,
        provider::{CHATGPT_MODEL_PREFIX, GROK_MODEL_PREFIX, Plan},
    },
    cached::Cached,
    lock,
    protocol::{
        ApiError, JobModel, ModelChoiceInfo, ModelSetting, ModelTest, ModelUse, OwnerModelChoices,
        OwnerModels, SharedUse,
    },
    store::Seat,
    tools::media::{MediaCatalog, Services},
};
use anyhow::Result;
use flashmind::types::{
    CompletionRequest, Message, Model, ModelCategory, ModelInfo, Provider, ReasoningLevel,
    SamplingParams, StreamEvent, ToolDefinition,
};
use futures::StreamExt;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// How long OpenRouter's list of models is kept before it is fetched again.
const CATALOG_FOR: Duration = Duration::from_secs(60 * 60);

/// Timeout for fetching the OpenRouter decision models list.
const DECISION_CATALOG_TIMEOUT: Duration = Duration::from_secs(10);

/// OpenRouter's decision models list endpoint.
const OPENROUTER_DECISION_MODELS_URL: &str =
    "https://openrouter.ai/api/v1/models?output_modalities=decisions";

/// How long the one-token check of a picked model may take, inside the app's wait for an answer.
const PROBE_TIMEOUT: Duration = Duration::from_secs(25);

/// Default model for Small helpers (chat titles, starter suggestions, follow-ups and summaries).
const DEFAULT_HELPERS_MODEL: &str = "deepseek/deepseek-v4.1-flash-1214";

fn default_helpers_model() -> Model {
    Model {
        provider: Provider::OpenRouter,
        model: flashmind::types::AliasedModel {
            name: DEFAULT_HELPERS_MODEL.to_owned(),
            real_name: None,
        },
    }
}

/// Decision models Settings recommends, ranked first in the Decisions picker.
const SUGGESTED_DECISIONS: [&str; 5] = [
    "google/gemini-decision-2",
    "subquadratic/subq-snap-1.3",
    "typesafe/jev-1.16",
    "nace-ai/drex-max-v2",
    "liquid/d1.3",
];

/// The models Settings recommends, with the time to their first words measured
/// through OpenRouter under the privacy settings (December 2026).
const SUGGESTED: [Recommended; 5] = [
    Recommended {
        id: "openai/gpt-6.3-astra",
        first_token_ms: 1300,
    },
    Recommended {
        id: "openai/gpt-6.1-terra",
        first_token_ms: 900,
    },
    Recommended {
        id: "openai/gpt-6-luna",
        first_token_ms: 630,
    },
    Recommended {
        id: "anthropic/claude-haiku-5.5",
        first_token_ms: 550,
    },
    Recommended {
        id: "deepseek/deepseek-v4.1-flash-1214",
        first_token_ms: 350,
    },
];

/// A recommended model and how soon it starts answering.
struct Recommended {
    id: &'static str,
    first_token_ms: u32,
}

fn recommended(id: &str) -> Option<(usize, &'static Recommended)> {
    SUGGESTED
        .iter()
        .enumerate()
        .find(|(_, recommended)| recommended.id == id)
}

/// One person's picks of a model and a thinking level for each job; a job without
/// one runs as the config says.
#[derive(Debug, Default)]
pub(crate) struct Picked {
    models: HashMap<TurnKind, Model>,
    thinking: HashMap<TurnKind, ReasoningLevel>,
}

impl Picked {
    pub(crate) fn get(&self, kind: TurnKind) -> Option<&Model> {
        self.models.get(&kind)
    }

    fn set(&mut self, kind: TurnKind, model: Option<Model>) {
        match model {
            Some(model) => self.models.insert(kind, model),
            None => self.models.remove(&kind),
        };
    }

    pub(crate) fn thinking(&self, kind: TurnKind) -> Option<ReasoningLevel> {
        self.thinking.get(&kind).copied()
    }

    fn set_thinking(&mut self, kind: TurnKind, thinking: Option<ReasoningLevel>) {
        match thinking {
            Some(thinking) => self.thinking.insert(kind, thinking),
            None => self.thinking.remove(&kind),
        };
    }
}

/// One seat's models.
type Listing = Cached<Arc<[ModelInfo]>>;

/// The models each person can run on, kept for `CATALOG_FOR`.
#[derive(Default)]
pub(crate) struct Catalog {
    listed: Mutex<HashMap<Seat, Arc<Listing>>>,
    decisions: Cached<Arc<[ModelChoiceInfo]>>,
    media: Cached<MediaCatalog>,
}

#[derive(serde::Deserialize)]
struct DecisionCatalogResponse {
    data: Vec<DecisionCatalogEntry>,
}

#[derive(serde::Deserialize)]
struct DecisionCatalogEntry {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    context_length: Option<u32>,
    #[serde(default)]
    architecture: Option<DecisionCatalogArchitecture>,
    #[serde(default)]
    pricing: Option<DecisionCatalogPricing>,
}

#[derive(serde::Deserialize)]
struct DecisionCatalogArchitecture {
    #[serde(default)]
    input_modalities: Vec<String>,
}

#[derive(serde::Deserialize)]
struct DecisionCatalogPricing {
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    completion: Option<String>,
}

fn parse_price_per_million(raw: Option<&str>) -> Option<f64> {
    let per_token: f64 = raw?.parse().ok()?;
    (per_token >= 0.0).then_some(per_token * 1_000_000.0)
}

fn decision_rank(id: &str) -> Option<usize> {
    SUGGESTED_DECISIONS.iter().position(|entry| *entry == id)
}

/// Sorts `choice` by its place in a suggested list, then by name for the rest.
fn ranked(rank: Option<usize>, choice: &ModelChoiceInfo) -> (usize, String, String) {
    match rank {
        Some(rank) => (rank, String::new(), String::new()),
        None => (usize::MAX, choice.name.to_lowercase(), choice.id.clone()),
    }
}

pub(crate) fn decision_choices_from_json(body: &str) -> Option<Vec<ModelChoiceInfo>> {
    let parsed: DecisionCatalogResponse = serde_json::from_str(body).ok()?;
    let mut choices: Vec<ModelChoiceInfo> = parsed
        .data
        .into_iter()
        .map(|entry| {
            let input_modalities = entry
                .architecture
                .map(|arch| arch.input_modalities)
                .unwrap_or_default();
            let input_price = entry
                .pricing
                .as_ref()
                .and_then(|pricing| parse_price_per_million(pricing.prompt.as_deref()));
            let output_price = entry
                .pricing
                .as_ref()
                .and_then(|pricing| parse_price_per_million(pricing.completion.as_deref()));
            let suggested = decision_rank(&entry.id).is_some();

            ModelChoiceInfo {
                name: entry.name.unwrap_or_else(|| entry.id.clone()),
                id: entry.id,
                context_length: entry.context_length.filter(|len| *len > 0),
                input_price,
                output_price,
                images: input_modalities.iter().any(|m| m == "image"),
                audio: input_modalities.iter().any(|m| m == "audio"),
                suggested,
                first_token_ms: None,
                reasoning: Some(false),
            }
        })
        .collect();

    choices.sort_by_cached_key(|choice| ranked(decision_rank(&choice.id), choice));
    Some(choices)
}

impl Catalog {
    /// Clears cached model listings so the next call fetches fresh models.
    pub(crate) fn clear(&self) {
        // A list still being read goes to the entry dropped here.
        lock(&self.listed).clear();
        self.decisions.clear();
        self.media.clear();
    }

    /// Every model `user` can run on, from the cache unless it is older than `CATALOG_FOR`
    /// or `fresh` asks for a new list. An old list beats none when OpenRouter is unreachable;
    /// `None` when the provider never listed anything.
    pub(crate) async fn models(
        &self,
        app: &App,
        user: &str,
        fresh: bool,
    ) -> Option<Arc<[ModelInfo]>> {
        let listed = lock(&self.listed)
            .entry(app.seat(user))
            .or_default()
            .clone();
        let read = async {
            let models = billed_to(user, app.provider.list_models()).await?;
            Some(models.into())
        };
        listed.get(lasts(fresh), read).await
    }

    /// OpenRouter decision models, cached for `CATALOG_FOR`; `None` when unreachable.
    pub(crate) async fn decision_models(&self, fresh: bool) -> Option<Arc<[ModelChoiceInfo]>> {
        let read = async { fetch_decision_models().await.map(Into::into) };
        self.decisions.get(lasts(fresh), read).await
    }

    /// Connected media models and per-unit prices, cached for `CATALOG_FOR`.
    pub(crate) async fn media(&self, services: Services, fresh: bool) -> Option<MediaCatalog> {
        let plan = services.plan_models();
        let read = async move { services.media_catalog().await };
        let shared = self.media.get(lasts(fresh), read).await;

        if plan.is_empty() {
            return shared;
        }

        let mut catalog = shared.unwrap_or_default();
        catalog.models = catalog.models.iter().cloned().chain(plan).collect();
        Some(catalog)
    }
}

/// How long a kept list does for a call; not at all when it asks for a `fresh` one.
fn lasts(fresh: bool) -> Duration {
    match fresh {
        true => Duration::ZERO,
        false => CATALOG_FOR,
    }
}

async fn fetch_decision_models() -> Option<Vec<ModelChoiceInfo>> {
    let client = thingy_proto::https::client()
        .timeout(DECISION_CATALOG_TIMEOUT)
        .build()
        .ok()?;
    let response = client
        .get(OPENROUTER_DECISION_MODELS_URL)
        .send()
        .await
        .ok()?;

    if !response.status().is_success() {
        return None;
    }

    let body = response.text().await.ok()?;
    decision_choices_from_json(&body)
}

/// The models the picker lists: those that write text and call tools, but not the
/// `:batch` variants, which answer late. The suggested ones first, fastest first, then
/// the rest by name.
pub(crate) fn model_choices(listed: &[ModelInfo]) -> Vec<ModelChoiceInfo> {
    let plan = |id: &str| id.starts_with(CHATGPT_MODEL_PREFIX) || id.starts_with(GROK_MODEL_PREFIX);
    let mut choices: Vec<ModelChoiceInfo> = listed
        .iter()
        .filter(|info| {
            info.categories.contains(&ModelCategory::Chat)
                && info.capabilities.tool_calling
                && !info.id.ends_with(":batch")
        })
        .map(|info| ModelChoiceInfo {
            id: info.id.clone(),
            name: info.name.clone().unwrap_or_else(|| info.id.clone()),
            context_length: info.context_length,
            input_price: per_million(info.pricing.prompt),
            output_price: per_million(info.pricing.completion),
            images: info.capabilities.images,
            audio: info.capabilities.audio,
            suggested: recommended(&info.id).is_some() || plan(&info.id),
            first_token_ms: recommended(&info.id)
                .map(|(_, recommended)| recommended.first_token_ms),
            reasoning: Some(info.capabilities.reasoning),
        })
        .collect();

    // A plan's own models come first, in the order it lists them.
    choices.sort_by_cached_key(|choice| {
        let rank = recommended(&choice.id).map(|(at, _)| at);
        (!plan(&choice.id)).then(|| ranked(rank, choice))
    });
    choices
}

/// Why `model` failed its one-token check, from the provider's `error`, in words the
/// owner can act on.
pub(crate) fn probe_failure(model: &Model, error: &str) -> String {
    let lower = error.to_ascii_lowercase();
    let reason = if lower.contains("subscription_sharing_usage_limit_exceeded") {
        "your ChatGPT plan usage limit was reached; manage usage at https://chatgpt.com/settings/usage"
            .to_owned()
    } else if lower.contains("data policy") || lower.contains("zero data retention") {
        "no endpoint matches the privacy settings: it needs a provider that keeps no data \
         and does not train on it"
            .to_owned()
    } else if lower.contains("quantization") {
        "no endpoint runs it at fp8 precision or better".to_owned()
    } else if lower.contains("no endpoints found") || lower.contains("no allowed providers") {
        "no endpoint serves it with tool calls under the privacy settings".to_owned()
    } else if matches!(provider_status(error), Some(401..=403 | 429))
        || provider_message(error).is_none()
    {
        failure_message(error).trim_end_matches('.').to_owned()
    } else {
        let said = provider_message(error).unwrap_or_default();
        let vendor = match DirectService::of(model) {
            Some(service) => service.name(),
            None => Plan::of(model).map_or("OpenRouter", Plan::name),
        };
        format!("{vendor} said \"{}\"", said.trim_end_matches('.'))
    };

    format!("{} does not work here: {reason}.", display_model_id(model))
}

/// The `message` of the JSON error body in a provider error, if it has one.
fn provider_message(error: &str) -> Option<String> {
    let body = &error[error.find('{')?..];
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let message = value.pointer("/error/message")?.as_str()?.trim();
    (!message.is_empty()).then(|| message.chars().take(300).collect())
}

impl TryFrom<ModelUse> for TurnKind {
    type Error = ApiError;

    fn try_from(kind: ModelUse) -> Result<Self, ApiError> {
        match kind {
            ModelUse::Chat => Ok(Self::Chat),
            ModelUse::Voice => Ok(Self::Voice),
            ModelUse::Background => Ok(Self::Background),
            ModelUse::SubAgents => Ok(Self::SubAgents),
            ModelUse::EventTriage => Ok(Self::EventTriage),
            ModelUse::SkillReviewer => Ok(Self::SkillReviewer),
            ModelUse::ImprovementReviewer => Ok(Self::ImprovementReviewer),
            ModelUse::Helpers => Ok(Self::Helpers),
            ModelUse::Routines | ModelUse::Decisions | ModelUse::Unknown => {
                Err(ApiError::bad_request("unknown kind of turn"))
            }
        }
    }
}

impl From<TurnKind> for ModelUse {
    fn from(kind: TurnKind) -> Self {
        match kind {
            TurnKind::Chat => Self::Chat,
            TurnKind::Voice => Self::Voice,
            TurnKind::Background => Self::Background,
            TurnKind::SubAgents => Self::SubAgents,
            TurnKind::EventTriage => Self::EventTriage,
            TurnKind::SkillReviewer => Self::SkillReviewer,
            TurnKind::ImprovementReviewer => Self::ImprovementReviewer,
            TurnKind::Helpers => Self::Helpers,
        }
    }
}

/// Wire/UI model id: `openai:<slug>` for ChatGPT plan models, `<service>:<model>` for a
/// direct service's, `vendor/model` for OpenRouter.
pub(crate) fn display_model_id(model: &Model) -> String {
    if let Some(service) = DirectService::of(model) {
        return service.model_id(model.name());
    }

    match Plan::of(model) {
        Some(plan) => format!("{}{}", plan.model_prefix(), model.name()),
        None => model.name().to_owned(),
    }
}

/// Parses a model id accepted by Settings and per-turn overrides:
/// - `openai:<slug>` for ChatGPT plan usage
/// - `mistral:<model>`, `venice:<model>`, `zai:<model>` or `xai:<model>` for a direct service
/// - `vendor/model` or `openrouter:vendor/model` for OpenRouter
pub(crate) fn openrouter_model(id: &str) -> Result<Model, ApiError> {
    let id = id.trim();

    let plan = [Plan::ChatGpt, Plan::Grok]
        .into_iter()
        .find_map(|plan| Some((plan, id.strip_prefix(plan.model_prefix())?)));

    if let Some((plan, slug)) = plan {
        let example = match plan {
            Plan::ChatGpt => ", such as openai:gpt-6.2-sol",
            Plan::Grok => ", such as grok:grok-4.7",
        };
        if slug.is_empty() || slug.len() > 200 || slug.contains(char::is_whitespace) {
            return Err(ApiError::bad_request(format!(
                "\"{id}\" is not a valid {} model id{example}",
                plan.name()
            )));
        }

        return id.parse().map_err(|_| {
            ApiError::bad_request(format!("\"{id}\" is not a valid {} model id", plan.name()))
        });
    }

    if let Some((service, name)) = DirectService::of_id(id) {
        let invalid = || {
            let service = service.name();
            ApiError::bad_request(format!("\"{id}\" is not a valid {service} model id"))
        };

        if name.is_empty() || name.len() > 200 || name.contains([' ', '\t', '\n', ',']) {
            return Err(invalid());
        }

        return id.parse().map_err(|_| invalid());
    }

    let id = id.strip_prefix("openrouter:").unwrap_or(id);

    if id.is_empty() || id.contains(char::is_whitespace) || !id.contains('/') {
        return Err(ApiError::bad_request(format!(
            "\"{id}\" is not an OpenRouter or ChatGPT model id, such as {}",
            SUGGESTED[0].id
        )));
    }

    format!("openrouter:{id}")
        .parse()
        .map_err(|_| ApiError::bad_request(format!("\"{id}\" is not an OpenRouter model id")))
}

/// The decision model `id` names, or why it names none.
fn decision_model(id: &str) -> Result<DecisionModel, ApiError> {
    id.parse()
        .map_err(|error: NotADecisionModel| ApiError::bad_request(error.to_string()))
}

/// The decision models Google serves on the server's own key, at its list price.
fn google_decision_choices() -> Vec<ModelChoiceInfo> {
    vec![ModelChoiceInfo {
        id: DecisionModel::Google(GOOGLE_DECISION_MODEL.to_owned()).to_string(),
        name: "Google: Gemini Decision 2 (your Google key)".to_owned(),
        context_length: Some(262_144),
        input_price: Some(0.10),
        output_price: Some(0.0),
        images: true,
        audio: true,
        suggested: true,
        first_token_ms: None,
        reasoning: Some(false),
    }]
}

impl App {
    /// Reads everyone's picks, once at start.
    pub async fn load_owner_models(&self) -> Result<()> {
        self.load_picks(&Seat::Admin).await?;

        for member in self.store.members().await? {
            self.load_picks(&Seat::Member(member.user_id)).await?;
        }

        if let Some(decision) = self.decision()
            && let Some(id) = self.store.decision_model().await?
        {
            match decision_model(&id) {
                Ok(model) => decision.set_picked(Some(model)),
                Err(error) => log::warn!("ignoring the saved decision model {id:?}: {error}"),
            }
        }

        Ok(())
    }

    async fn load_picks(&self, seat: &Seat) -> Result<()> {
        for kind in TurnKind::ALL {
            if let Some(thinking) = self.store.picked_thinking(seat, kind).await? {
                self.picked_mut(seat, |picked| picked.set_thinking(kind, Some(thinking)));
            }

            let Some(id) = self.store.picked_model(seat, kind).await? else {
                continue;
            };

            match openrouter_model(&id) {
                Ok(model) => self.picked_mut(seat, |picked| picked.set(kind, Some(model))),
                Err(error) => log::warn!("ignoring the saved model {id:?}: {error}"),
            }
        }

        Ok(())
    }

    /// Whose settings `user` runs on.
    pub(crate) fn seat(&self, user: &str) -> Seat {
        self.store.access().seat(user)
    }

    /// `user`'s pick for turns of `kind`, if any.
    pub(crate) fn job_pick(&self, user: &str, kind: TurnKind) -> Option<Model> {
        crate::read(&self.picked)
            .get(&self.seat(user))?
            .get(kind)
            .cloned()
    }

    /// `user`'s thinking level for jobs of `kind`; `None` thinks as the config says.
    pub(crate) fn thinking_pick(&self, user: &str, kind: TurnKind) -> Option<ReasoningLevel> {
        crate::read(&self.picked)
            .get(&self.seat(user))?
            .thinking(kind)
    }

    fn picked_mut(&self, seat: &Seat, change: impl FnOnce(&mut Picked)) {
        change(crate::write(&self.picked).entry(seat.clone()).or_default());
    }

    /// The config's model for jobs of `kind`: work beside the chats on its own config
    /// model, the memory keeper's when the config names none.
    pub(crate) fn config_model(&self, kind: TurnKind) -> Model {
        match kind {
            TurnKind::Chat | TurnKind::SubAgents => self.models.default_model().clone(),
            TurnKind::Helpers => default_helpers_model(),
            TurnKind::Voice => self.voice.config().turn_model.clone(),
            TurnKind::Background => self.memory_model.model.clone(),
            TurnKind::EventTriage | TurnKind::SkillReviewer | TurnKind::ImprovementReviewer => self
                .background_models
                .iter()
                .find(|config| config.job == Into::<ModelUse>::into(kind))
                .map_or_else(
                    || self.memory_model.model.clone(),
                    |config| config.model.clone(),
                ),
        }
    }

    /// Whether `user` owns this assistant, the server's owner.
    pub(crate) async fn is_owner(&self, user: &User) -> Result<bool> {
        Ok(self.instance_owner().await?.as_deref() == Some(user.id()))
    }

    /// The models the assistant runs on, as `user` sees them.
    pub async fn owner_models(&self, user: &User) -> Result<OwnerModels> {
        let setting = |kind| ModelSetting {
            model: display_model_id(&self.model_for(user.id(), kind)),
            default: display_model_id(&self.model_without_pick(user.id(), kind)),
            picked: self.job_pick(user.id(), kind).is_some(),
            thinking: self.thinking_pick(user.id(), kind),
            default_thinking: Some(self.config_thinking(kind)),
        };
        // The decision model is the server's, so only its admin sees and picks it.
        let admin = self.is_owner(user).await?;
        let mut jobs: Vec<JobModel> = TurnKind::ALL
            .into_iter()
            .map(|kind| JobModel {
                job: kind.into(),
                follows: None,
                setting: setting(kind),
            })
            .collect();

        if let Some(decision) = self.decision().filter(|_| admin) {
            jobs.push(JobModel {
                job: ModelUse::Decisions,
                follows: None,
                setting: ModelSetting {
                    model: decision.model().to_string(),
                    default: decision.default_model().to_string(),
                    picked: decision.picked().is_some(),
                    thinking: None,
                    default_thinking: None,
                },
            });
        }

        Ok(OwnerModels {
            // Everyone picks the models of their own chats.
            can_change: true,
            chat: setting(TurnKind::Chat),
            voice: setting(TurnKind::Voice),
            background: Some(setting(TurnKind::Background)),
            suggested: SUGGESTED
                .iter()
                .map(|recommended| recommended.id.to_owned())
                .collect(),
            jobs,
        })
    }

    /// What a job runs on while it has no pick of its own. When the server is
    /// connected to ChatGPT only (no OpenRouter), unpicked OpenRouter config
    /// defaults automatically fall back to the first available ChatGPT model.
    pub(crate) fn model_without_pick(&self, user: &str, kind: TurnKind) -> Model {
        let configured = self.config_model(kind);
        if self.plan_only(user)
            && (Plan::of(&configured).is_none() || !self.provider_supports(user, &configured))
            && let Some(own) = self.plan_default_model(user)
        {
            return own;
        }
        configured
    }

    /// The config's thinking level for jobs of `kind`: the chat's for work in a chat,
    /// low for the helpers and chat reviews, as their plain completions ask.
    pub(crate) fn config_thinking(&self, kind: TurnKind) -> ReasoningLevel {
        match kind {
            TurnKind::Chat | TurnKind::SubAgents => self.llm.reasoning,
            TurnKind::Voice => self.voice.config().turn_thinking,
            TurnKind::Background => self.memory_model.thinking,
            TurnKind::Helpers => ReasoningLevel::Low,
            TurnKind::EventTriage | TurnKind::SkillReviewer | TurnKind::ImprovementReviewer => self
                .background_models
                .iter()
                .find(|config| config.job == Into::<ModelUse>::into(kind))
                .map_or(self.memory_model.thinking, |config| config.thinking),
        }
    }

    /// `user` picks how long their jobs of `kind` think; `None` goes back to the config's.
    pub async fn set_job_thinking(
        &self,
        user: &User,
        kind: ModelUse,
        thinking: Option<ReasoningLevel>,
    ) -> Result<OwnerModels, ApiError> {
        if kind == ModelUse::Decisions {
            return Err(ApiError::bad_request(
                "decision models do not take a thinking level",
            ));
        }

        let kind = TurnKind::try_from(kind)?;
        let seat = self.seat(user.id());
        self.store
            .set_picked_thinking(&seat, kind, thinking, user.id())
            .await?;
        log::info!("a thinking level was picked; user={user} kind={kind:?} thinking={thinking:?}");
        self.picked_mut(&seat, |picked| picked.set_thinking(kind, thinking));
        Ok(self.owner_models(user).await?)
    }

    /// The models `user` may pick; none when the provider lists nothing.
    pub async fn owner_model_choices(&self, user: &User) -> OwnerModelChoices {
        let (listed, decisions, media) = tokio::join!(
            self.catalog.models(self, user.id(), false),
            async {
                let decision = self.decision().filter(|_| !user.is_member())?;
                let mut choices = if decision.on_google() {
                    google_decision_choices()
                } else {
                    Vec::new()
                };

                if decision.on_openrouter()
                    && let Some(listed) = self.catalog.decision_models(false).await
                {
                    choices.extend(listed.iter().cloned());
                }

                Some(choices)
            },
            async {
                // A member sees no media of the server's keys here, only their own plan's.
                if user.is_member() || !user.may_use(SharedUse::Media) {
                    return MediaCatalog {
                        models: self.media_services(user).plan_models().into(),
                        ..Default::default()
                    };
                }

                self.catalog
                    .media(self.media_services(user), false)
                    .await
                    .unwrap_or_default()
            }
        );

        OwnerModelChoices {
            models: listed.as_deref().map(model_choices).unwrap_or_default(),
            decision_models: decisions.unwrap_or_default(),
            media_prices: media.prices.iter().cloned().collect(),
            media_models: media.models.iter().cloned().collect(),
        }
    }

    /// `user` picks `model` for their turns of `kind`; `None` goes back to the config's.
    pub async fn set_owner_model(
        &self,
        user: &User,
        kind: ModelUse,
        model: Option<&str>,
    ) -> Result<OwnerModels, ApiError> {
        if kind == ModelUse::Decisions {
            if !self.is_owner(user).await? {
                return Err(ApiError::Unauthorized {});
            }

            let Some(decision) = self.decision() else {
                return Err(ApiError::bad_request(
                    "decision models are not configured on this server",
                ));
            };
            let picked = model.map(decision_model).transpose()?;

            if let Some(model) = &picked
                && !decision.serves(model)
            {
                return Err(ApiError::bad_request(match model {
                    DecisionModel::OpenRouter(_) => {
                        "OpenRouter is not connected. Connect OpenRouter in Settings > Models first."
                    }
                    DecisionModel::Google(_) => {
                        "There is no Google key. Add one in Settings > Models first."
                    }
                }));
            }

            let id = picked.as_ref().map(ToString::to_string);
            self.store
                .set_decision_model(id.as_deref(), user.id())
                .await?;
            log::info!("owner picked a decision model; user={user} model={id:?}");
            decision.set_picked(picked);
            return Ok(self.owner_models(user).await?);
        }

        let kind = TurnKind::try_from(kind)?;
        let model = model.map(openrouter_model).transpose()?;

        if let Some(model) = &model {
            self.check_listed(user, model).await?;
        }

        let id = model.as_ref().map(ToString::to_string);
        let seat = self.seat(user.id());
        self.store
            .set_picked_model(&seat, kind, id.as_deref(), user.id())
            .await?;
        log::info!("a model was picked; user={user} kind={kind:?} model={id:?}");
        self.picked_mut(&seat, |picked| picked.set(kind, model));
        Ok(self.owner_models(user).await?)
    }

    /// Refuses a model the connected provider does not list. A provider that lists
    /// nothing lets it through, and a turn on it says what went wrong.
    async fn check_listed(&self, user: &User, model: &Model) -> Result<(), ApiError> {
        if !self.provider_supports(user.id(), model) {
            let kept_off = self
                .provider_auth
                .as_ref()
                .is_some_and(|auth| auth.multi.has_openrouter());
            let msg = if let Some(service) = DirectService::of(model) {
                let off = self
                    .provider_auth
                    .as_ref()
                    .is_some_and(|auth| !auth.multi.direct_chat_allowed(service));

                if off {
                    service.turned_off()
                } else if user.is_member() {
                    service.not_shared()
                } else {
                    service.not_connected()
                }
            } else if let Some(plan) = Plan::of(model) {
                plan.not_connected()
            } else if user.is_member() {
                "This server does not share OpenRouter. Pick a ChatGPT model."
            } else if kept_off {
                "OpenRouter is turned off for chat. Allow it in Settings > Models first."
            } else {
                "OpenRouter is not connected. Connect OpenRouter in Settings > Models first."
            };
            return Err(ApiError::bad_request(msg));
        }

        let target = display_model_id(model);
        let listed = match self.catalog.models(self, user.id(), false).await {
            Some(listed) if listed.iter().any(|info| info.id == target) => Some(listed),
            // A model listed since the cached list was fetched.
            _ => self.catalog.models(self, user.id(), true).await,
        };
        let Some(listed) = listed else {
            log::warn!("the provider lists no models; not checking model={model}");
            return Ok(());
        };

        if listed.iter().any(|info| info.id == target) {
            return Ok(());
        }

        if let Some(plan) = Plan::of(model) {
            return Err(ApiError::bad_request(format!(
                "Your {} account does not list model \"{}\".",
                plan.name(),
                model.name()
            )));
        }

        if let Some(service) = DirectService::of(model) {
            let kind = match service {
                DirectService::Venice => "private model",
                DirectService::Mistral | DirectService::Zai | DirectService::Xai => "model",
            };
            return Err(ApiError::bad_request(format!(
                "{} lists no {kind} \"{}\".",
                service.name(),
                model.name()
            )));
        }

        Err(ApiError::bad_request(format!(
            "OpenRouter has no model \"{}\". Check the id on openrouter.ai/models.",
            model.name()
        )))
    }
}

impl App {
    /// `user` tries `model` with a tiny probe request.
    pub async fn test_owner_model(
        &self,
        user: &User,
        model: &str,
        kind: Option<ModelUse>,
    ) -> Result<ModelTest, ApiError> {
        if kind == Some(ModelUse::Decisions) {
            if !self.is_owner(user).await? {
                return Err(ApiError::Unauthorized {});
            }

            let Some(decision) = self.decision() else {
                return Err(ApiError::bad_request(
                    "decision models are not configured on this server",
                ));
            };
            let id = decision_model(model)?;
            let started = Instant::now();
            let tried = decision.probe(&id).await;
            let total_ms = millis(started.elapsed());

            return Ok(model_test(tried.map(Some), total_ms));
        }

        let model = openrouter_model(model)?;
        let started = Instant::now();
        let tried = self.try_model(&model, user).await;
        let total_ms = millis(started.elapsed());

        Ok(model_test(tried, total_ms))
    }

    /// Asks `model` for one token with one tool, routed as the assistant's turns are, so
    /// a model with no endpoint that keeps to the privacy settings fails here. Answers how
    /// soon its first words came, or why it failed in words the owner can act on.
    async fn try_model(&self, model: &Model, user: &User) -> Result<Option<Duration>, String> {
        let request = CompletionRequest {
            model: model.clone(),
            messages: vec![Message::user("Say hi.".to_owned())],
            tools: vec![ToolDefinition {
                name: "noop".into(),
                description: "Does nothing.".into(),
                deferred: false,
                namespace: None,
                parameters: serde_json::json!({ "type": "object", "properties": {} }),
            }],
            max_tokens: Some(1),
            reasoning: ReasoningLevel::Off,
            reasoning_summary: None,
            sampling: SamplingParams::default(),
            modalities: Vec::new(),
            audio_config: None,
            image_config: None,
            user: Some(user.id().to_owned()),
            provider_preferences: self.routing_for(model),
            session_id: None,
        };
        let started = Instant::now();
        let mut stream = self.provider.complete(request);
        let drained = tokio::time::timeout(PROBE_TIMEOUT, async {
            let mut first = None;

            while let Some(event) = stream.next().await {
                if first.is_none()
                    && matches!(
                        event,
                        Ok(StreamEvent::ContentDelta(_)
                            | StreamEvent::ReasoningDelta(_)
                            | StreamEvent::ToolCallStart { .. })
                    )
                {
                    first = Some(started.elapsed());
                }

                event?;
            }

            anyhow::Ok(first)
        })
        .await;

        match drained {
            Ok(Ok(first)) => Ok(first),
            Ok(Err(error)) => {
                let error = format!("{error:#}");
                log::warn!("a model failed its check; model={model} error={error}");
                Err(probe_failure(model, &error))
            }
            Err(_) => Err(format!(
                "{} does not work here: it did not answer within {} seconds.",
                model.name(),
                PROBE_TIMEOUT.as_secs()
            )),
        }
    }
}

/// What a check of a model that took `total_ms` tells the owner.
fn model_test(tried: Result<Option<Duration>, String>, total_ms: u32) -> ModelTest {
    let (first_token_ms, error) = match tried {
        Ok(first) => (first.map(millis), None),
        Err(error) => (None, Some(error)),
    };

    ModelTest {
        ok: error.is_none(),
        first_token_ms,
        total_ms,
        error,
    }
}

/// `duration` in whole milliseconds, saturating.
fn millis(duration: Duration) -> u32 {
    u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}
