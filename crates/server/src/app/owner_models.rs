//! The models the owner picks for each of the assistant's jobs, over the config's.
//! Kept in `server_settings`, so a pick outlives restarts and the read-only config.

use super::{
    App, TurnKind,
    run::{failure_message, provider_status},
};
use crate::{
    AsyncMutex,
    account::user::User,
    agent::{
        decision::{DecisionModel, GOOGLE_DECISION_MODEL, NotADecisionModel},
        models::per_million,
    },
    protocol::{
        ApiError, JobModel, ModelChoiceInfo, ModelSetting, ModelTest, ModelUse, OwnerModelChoices,
        OwnerModels,
    },
};
use anyhow::Result;
use flashmind::types::{
    CompletionRequest, Message, Model, ModelCategory, ModelInfo, Provider, ReasoningLevel,
    SamplingParams, StreamEvent, ToolDefinition,
};
use futures::StreamExt;
use std::{
    collections::HashMap,
    sync::{Arc, PoisonError},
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

/// The owner's picks of a model and a thinking level for each job; a job without
/// one runs as the config says.
#[derive(Debug, Default)]
pub(super) struct Picked {
    models: HashMap<TurnKind, Model>,
    thinking: HashMap<TurnKind, ReasoningLevel>,
}

impl Picked {
    pub(super) fn get(&self, kind: TurnKind) -> Option<&Model> {
        self.models.get(&kind)
    }

    fn set(&mut self, kind: TurnKind, model: Option<Model>) {
        match model {
            Some(model) => self.models.insert(kind, model),
            None => self.models.remove(&kind),
        };
    }

    pub(super) fn thinking(&self, kind: TurnKind) -> Option<ReasoningLevel> {
        self.thinking.get(&kind).copied()
    }

    fn set_thinking(&mut self, kind: TurnKind, thinking: Option<ReasoningLevel>) {
        match thinking {
            Some(thinking) => self.thinking.insert(kind, thinking),
            None => self.thinking.remove(&kind),
        };
    }
}

/// OpenRouter's models, fetched at most once in `CATALOG_FOR`.
#[derive(Default)]
pub(super) struct Catalog {
    listed: AsyncMutex<Option<Listing>>,
    decisions: AsyncMutex<Option<DecisionListing>>,
}

struct Listing {
    at: Instant,
    models: Arc<[ModelInfo]>,
}

struct DecisionListing {
    at: Instant,
    models: Arc<[ModelChoiceInfo]>,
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

    choices.sort_by(|a, b| match (decision_rank(&a.id), decision_rank(&b.id)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a
            .name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id)),
    });
    Some(choices)
}

impl Catalog {
    /// Clears cached model listings so the next call fetches fresh models.
    pub(super) async fn clear(&self) {
        *self.listed.lock().await = None;
        *self.decisions.lock().await = None;
    }

    /// Every listed model, from the cache unless it is older than `CATALOG_FOR` or
    /// `fresh` asks for a new list. `None` when the provider lists nothing.
    pub(super) async fn models(&self, app: &App, fresh: bool) -> Option<Arc<[ModelInfo]>> {
        let mut listed = self.listed.lock().await;

        if let Some(listing) = listed.as_ref()
            && !fresh
            && listing.at.elapsed() < CATALOG_FOR
        {
            return Some(listing.models.clone());
        }

        let Some(models) = app.provider.list_models().await else {
            // An old list beats none when OpenRouter is unreachable.
            return listed.as_ref().map(|listing| listing.models.clone());
        };

        let models: Arc<[ModelInfo]> = models.into();
        *listed = Some(Listing {
            at: Instant::now(),
            models: models.clone(),
        });
        Some(models)
    }

    /// OpenRouter decision models, cached for `CATALOG_FOR`; `None` when unreachable.
    pub(super) async fn decision_models(&self, fresh: bool) -> Option<Arc<[ModelChoiceInfo]>> {
        let mut listed = self.decisions.lock().await;

        if let Some(listing) = listed.as_ref()
            && !fresh
            && listing.at.elapsed() < CATALOG_FOR
        {
            return Some(listing.models.clone());
        }

        let fetched = fetch_decision_models().await;
        let Some(models) = fetched else {
            return listed.as_ref().map(|listing| listing.models.clone());
        };

        let models: Arc<[ModelChoiceInfo]> = models.into();
        *listed = Some(DecisionListing {
            at: Instant::now(),
            models: models.clone(),
        });
        Some(models)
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
    let mut chatgpt_order: HashMap<String, usize> = HashMap::new();
    let mut next_chatgpt = 0usize;

    for info in listed {
        if info.id.starts_with("openai:") {
            chatgpt_order.entry(info.id.clone()).or_insert_with(|| {
                let idx = next_chatgpt;
                next_chatgpt += 1;
                idx
            });
        }
    }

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
            suggested: recommended(&info.id).is_some() || chatgpt_order.contains_key(&info.id),
            first_token_ms: recommended(&info.id)
                .map(|(_, recommended)| recommended.first_token_ms),
            reasoning: Some(info.capabilities.reasoning),
        })
        .collect();
    let rank = |id: &str| recommended(id).map(|(at, _)| at);

    choices.sort_by(|a, b| {
        match (
            chatgpt_order.get(&a.id),
            chatgpt_order.get(&b.id),
            rank(&a.id),
            rank(&b.id),
        ) {
            (Some(a), Some(b), _, _) => a.cmp(b),
            (Some(_), None, _, _) => std::cmp::Ordering::Less,
            (None, Some(_), _, _) => std::cmp::Ordering::Greater,
            (None, None, Some(a), Some(b)) => a.cmp(&b),
            (None, None, Some(_), None) => std::cmp::Ordering::Less,
            (None, None, None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None, None, None) => a
                .name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id)),
        }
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
        let vendor = if model.provider == Provider::OpenAi {
            "ChatGPT"
        } else {
            "OpenRouter"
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
            ModelUse::Routines => Ok(Self::Routines),
            ModelUse::EventTriage => Ok(Self::EventTriage),
            ModelUse::SkillReviewer => Ok(Self::SkillReviewer),
            ModelUse::ImprovementReviewer => Ok(Self::ImprovementReviewer),
            ModelUse::Helpers => Ok(Self::Helpers),
            ModelUse::Decisions | ModelUse::Unknown => {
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
            TurnKind::Routines => Self::Routines,
            TurnKind::EventTriage => Self::EventTriage,
            TurnKind::SkillReviewer => Self::SkillReviewer,
            TurnKind::ImprovementReviewer => Self::ImprovementReviewer,
            TurnKind::Helpers => Self::Helpers,
        }
    }
}

/// Wire/UI model id: `openai:<slug>` for ChatGPT plan models, `vendor/model` for OpenRouter.
pub(crate) fn display_model_id(model: &Model) -> String {
    match model.provider {
        Provider::OpenAi => format!("openai:{}", model.name()),
        _ => model.name().to_owned(),
    }
}

/// Parses a model id accepted by Settings and per-turn overrides:
/// - `openai:<slug>` for ChatGPT plan usage
/// - `vendor/model` or `openrouter:vendor/model` for OpenRouter
pub(crate) fn openrouter_model(id: &str) -> Result<Model, ApiError> {
    let id = id.trim();

    if let Some(slug) = id.strip_prefix("openai:") {
        if slug.is_empty() || slug.len() > 200 || slug.contains(char::is_whitespace) {
            return Err(ApiError::bad_request(format!(
                "\"{id}\" is not a valid ChatGPT model id, such as openai:gpt-6.2-sol"
            )));
        }

        return format!("openai:{slug}").parse().map_err(|_| {
            ApiError::bad_request(format!("\"{id}\" is not a valid ChatGPT model id"))
        });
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
    /// Reads the owner's picks, once at start.
    pub async fn load_owner_models(&self) -> Result<()> {
        for kind in TurnKind::ALL {
            if let Some(thinking) = self.store.owner_thinking(kind).await? {
                self.picked_mut(|picked| picked.set_thinking(kind, Some(thinking)));
            }

            let Some(id) = self.store.owner_model(kind).await? else {
                continue;
            };

            match openrouter_model(&id) {
                Ok(model) => self.picked_mut(|picked| picked.set(kind, Some(model))),
                Err(error) => log::warn!("ignoring the saved model {id:?}: {error}"),
            }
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

    /// The owner's pick for turns of `kind`, if any.
    pub(super) fn owner_pick(&self, kind: TurnKind) -> Option<Model> {
        self.picked
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(kind)
            .cloned()
    }

    /// The owner's thinking level for jobs of `kind`, if any.
    pub(super) fn owner_thinking(&self, kind: TurnKind) -> Option<ReasoningLevel> {
        self.picked
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .thinking(kind)
    }

    fn picked_mut(&self, change: impl FnOnce(&mut Picked)) {
        change(&mut self.picked.write().unwrap_or_else(PoisonError::into_inner));
    }

    /// The config's model for jobs of `kind`: work beside the chats on its own config
    /// model, the memory keeper's when the config names none.
    pub(super) fn config_model(&self, kind: TurnKind) -> Model {
        match kind {
            TurnKind::Chat | TurnKind::SubAgents | TurnKind::Routines => {
                self.models.default_model().clone()
            }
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
    pub(super) async fn is_owner(&self, user: &User) -> Result<bool> {
        Ok(self.instance_owner().await?.as_deref() == Some(user.id()))
    }

    /// The models the assistant runs on, as `user` sees them.
    pub async fn owner_models(&self, user: &User) -> Result<OwnerModels> {
        let setting = |kind| ModelSetting {
            model: display_model_id(&self.model_for(kind)),
            default: display_model_id(&self.model_without_pick(kind)),
            picked: self.owner_pick(kind).is_some(),
            thinking: self.owner_thinking(kind),
            default_thinking: Some(self.thinking_without_pick(kind)),
        };
        let mut jobs: Vec<JobModel> = TurnKind::ALL
            .into_iter()
            .map(|kind| JobModel {
                job: kind.into(),
                follows: None,
                setting: setting(kind),
            })
            .collect();

        if let Some(decision) = self.decision() {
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
            can_change: self.is_owner(user).await?,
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
    pub(super) fn model_without_pick(&self, kind: TurnKind) -> Model {
        let configured = self.config_model(kind);
        if self.chatgpt_only()
            && configured.provider != Provider::OpenAi
            && let Some(chatgpt) = self.chatgpt_default_model()
        {
            return chatgpt;
        }
        configured
    }

    /// How long a job thinks while it has no thinking pick of its own.
    fn thinking_without_pick(&self, kind: TurnKind) -> ReasoningLevel {
        self.config_thinking(kind)
    }

    /// The config's thinking level for jobs of `kind`: the chat's for work in a chat,
    /// low for the helpers and chat reviews, as their plain completions ask.
    pub(super) fn config_thinking(&self, kind: TurnKind) -> ReasoningLevel {
        match kind {
            TurnKind::Chat | TurnKind::SubAgents | TurnKind::Routines => self.llm.reasoning,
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

    /// The owner picks how long jobs of `kind` think; `None` goes back to the config's.
    pub async fn set_job_thinking(
        &self,
        user: &User,
        kind: ModelUse,
        thinking: Option<ReasoningLevel>,
    ) -> Result<OwnerModels, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
        }

        if kind == ModelUse::Decisions {
            return Err(ApiError::bad_request(
                "decision models do not take a thinking level",
            ));
        }

        let kind = TurnKind::try_from(kind)?;
        self.store
            .set_owner_thinking(kind, thinking, user.id())
            .await?;
        log::info!(
            "owner picked a thinking level; user={user} kind={kind:?} thinking={thinking:?}"
        );
        self.picked_mut(|picked| picked.set_thinking(kind, thinking));
        Ok(self.owner_models(user).await?)
    }

    /// The OpenRouter models the owner may pick; none when the provider lists nothing.
    pub async fn owner_model_choices(&self) -> OwnerModelChoices {
        let (listed, decisions) = tokio::join!(self.catalog.models(self, false), async {
            let decision = self.decision()?;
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
        });

        OwnerModelChoices {
            models: listed.as_deref().map(model_choices).unwrap_or_default(),
            decision_models: decisions.unwrap_or_default(),
        }
    }

    /// The owner picks `model` for turns of `kind`; `None` goes back to the config's.
    pub async fn set_owner_model(
        &self,
        user: &User,
        kind: ModelUse,
        model: Option<&str>,
    ) -> Result<OwnerModels, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
        }

        if kind == ModelUse::Decisions {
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
            self.check_listed(model).await?;
        }

        let id = model.as_ref().map(ToString::to_string);
        self.store
            .set_owner_model(kind, id.as_deref(), user.id())
            .await?;
        log::info!("owner picked a model; user={user} kind={kind:?} model={id:?}");
        self.picked_mut(|picked| picked.set(kind, model));
        Ok(self.owner_models(user).await?)
    }

    /// Refuses a model the connected provider does not list. A provider that lists
    /// nothing lets it through, and a turn on it says what went wrong.
    async fn check_listed(&self, model: &Model) -> Result<(), ApiError> {
        if !self.provider_supports(model) {
            let kept_off = self
                .provider_auth
                .as_ref()
                .is_some_and(|auth| auth.multi.has_openrouter());
            let msg = if model.provider == Provider::OpenAi {
                "ChatGPT is not connected. Connect ChatGPT in Settings > Models first."
            } else if kept_off {
                "OpenRouter is turned off for chat. Allow it in Settings > Models first."
            } else {
                "OpenRouter is not connected. Connect OpenRouter in Settings > Models first."
            };
            return Err(ApiError::bad_request(msg));
        }

        let target = display_model_id(model);
        let listed = match self.catalog.models(self, false).await {
            Some(listed) if listed.iter().any(|info| info.id == target) => Some(listed),
            // A model listed since the cached list was fetched.
            _ => self.catalog.models(self, true).await,
        };
        let Some(listed) = listed else {
            log::warn!("the provider lists no models; not checking model={model}");
            return Ok(());
        };

        if listed.iter().any(|info| info.id == target) {
            return Ok(());
        }

        if model.provider == Provider::OpenAi {
            return Err(ApiError::bad_request(format!(
                "Your ChatGPT account does not list model \"{}\".",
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
    /// The owner tries `model` with a tiny probe request.
    pub async fn test_owner_model(
        &self,
        user: &User,
        model: &str,
        kind: Option<ModelUse>,
    ) -> Result<ModelTest, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
        }

        if kind == Some(ModelUse::Decisions) {
            let Some(decision) = self.decision() else {
                return Err(ApiError::bad_request(
                    "decision models are not configured on this server",
                ));
            };
            let id = decision_model(model)?;
            let started = Instant::now();
            let tried = decision.probe(&id).await;
            let total_ms = millis(started.elapsed());

            return Ok(match tried {
                Ok(elapsed) => ModelTest {
                    ok: true,
                    first_token_ms: Some(millis(elapsed)),
                    total_ms,
                    error: None,
                },
                Err(error) => ModelTest {
                    ok: false,
                    first_token_ms: None,
                    total_ms,
                    error: Some(error),
                },
            });
        }

        let model = openrouter_model(model)?;
        let started = Instant::now();
        let tried = self.try_model(&model, user).await;
        let total_ms = millis(started.elapsed());

        Ok(match tried {
            Ok(first) => ModelTest {
                ok: true,
                first_token_ms: first.map(millis),
                total_ms,
                error: None,
            },
            Err(error) => ModelTest {
                ok: false,
                first_token_ms: None,
                total_ms,
                error: Some(error),
            },
        })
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

/// `duration` in whole milliseconds, saturating.
fn millis(duration: Duration) -> u32 {
    u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}

#[cfg(test)]
#[path = "../tests/app_owner_models.rs"]
mod tests;
