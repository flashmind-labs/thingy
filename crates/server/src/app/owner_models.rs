//! The models the owner picks for each of the assistant's jobs, over the config's.
//! Kept in `server_settings`, so a pick outlives restarts and the read-only config.

use super::{
    App, TurnKind,
    run::{failure_message, provider_status},
};
use crate::{
    AsyncMutex,
    account::user::User,
    agent::models::per_million,
    protocol::{
        ApiError, JobModel, ModelChoiceInfo, ModelSetting, ModelTest, ModelUse, OwnerModelChoices,
        OwnerModels,
    },
};
use anyhow::Result;
use flashmind::types::{
    CompletionRequest, Message, Model, ModelCategory, ModelInfo, ReasoningLevel, SamplingParams,
    StreamEvent, ToolDefinition,
};
use futures::StreamExt;
use std::{
    collections::HashMap,
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

/// How long OpenRouter's list of models is kept before it is fetched again.
const CATALOG_FOR: Duration = Duration::from_secs(60 * 60);

/// How long the one-token check of a picked model may take, inside the app's wait for an answer.
const PROBE_TIMEOUT: Duration = Duration::from_secs(25);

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
}

struct Listing {
    at: Instant,
    models: Arc<[ModelInfo]>,
}

impl Catalog {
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
}

/// The models the picker lists: those that write text and call tools, but not the
/// `:batch` variants, which answer late. The suggested ones first, fastest first, then
/// the rest by name.
pub(crate) fn model_choices(listed: &[ModelInfo]) -> Vec<ModelChoiceInfo> {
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
            suggested: recommended(&info.id).is_some(),
            first_token_ms: recommended(&info.id)
                .map(|(_, recommended)| recommended.first_token_ms),
            reasoning: Some(info.capabilities.reasoning),
        })
        .collect();
    let rank = |id: &str| recommended(id).map(|(at, _)| at);

    choices.sort_by(|a, b| match (rank(&a.id), rank(&b.id)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a
            .name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id)),
    });
    choices
}

/// Why `model` failed its one-token check, from the provider's `error`, in words the
/// owner can act on.
pub(crate) fn probe_failure(model: &Model, error: &str) -> String {
    let lower = error.to_ascii_lowercase();
    let reason = if lower.contains("data policy") || lower.contains("zero data retention") {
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
        format!("OpenRouter said \"{}\"", said.trim_end_matches('.'))
    };

    format!("{} does not work here: {reason}.", model.name())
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
            ModelUse::Unknown => Err(ApiError::bad_request("unknown kind of turn")),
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

/// The OpenRouter model `id` names, given as `vendor/model` or `openrouter:vendor/model`.
pub(crate) fn openrouter_model(id: &str) -> Result<Model, ApiError> {
    let id = id.trim();
    let id = id.strip_prefix("openrouter:").unwrap_or(id);

    if id.is_empty() || id.contains(char::is_whitespace) || !id.contains('/') {
        return Err(ApiError::bad_request(format!(
            "\"{id}\" is not an OpenRouter model id, such as {}",
            SUGGESTED[0].id
        )));
    }

    format!("openrouter:{id}")
        .parse()
        .map_err(|_| ApiError::bad_request(format!("\"{id}\" is not an OpenRouter model id")))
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
            TurnKind::Chat | TurnKind::SubAgents | TurnKind::Routines | TurnKind::Helpers => {
                self.models.default_model().clone()
            }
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
    async fn is_owner(&self, user: &User) -> Result<bool> {
        Ok(self.instance_owner().await?.as_deref() == Some(user.id()))
    }

    /// The models the assistant runs on, as `user` sees them.
    pub async fn owner_models(&self, user: &User) -> Result<OwnerModels> {
        let setting = |kind| ModelSetting {
            model: self.model_for(kind).name().to_owned(),
            default: self.model_without_pick(kind).name().to_owned(),
            picked: self.owner_pick(kind).is_some(),
            thinking: self.owner_thinking(kind),
            default_thinking: Some(self.thinking_without_pick(kind)),
        };
        Ok(OwnerModels {
            can_change: self.is_owner(user).await?,
            chat: setting(TurnKind::Chat),
            voice: setting(TurnKind::Voice),
            background: Some(setting(TurnKind::Background)),
            suggested: SUGGESTED
                .iter()
                .map(|recommended| recommended.id.to_owned())
                .collect(),
            jobs: TurnKind::ALL
                .into_iter()
                .map(|kind| JobModel {
                    job: kind.into(),
                    follows: kind.follows().map(Into::into),
                    setting: setting(kind),
                })
                .collect(),
        })
    }

    /// What a job runs on while it has no pick of its own.
    fn model_without_pick(&self, kind: TurnKind) -> Model {
        kind.follows()
            .and_then(|parent| self.owner_pick(parent))
            .unwrap_or_else(|| self.config_model(kind))
    }

    /// How long a job thinks while it has no thinking pick of its own.
    fn thinking_without_pick(&self, kind: TurnKind) -> ReasoningLevel {
        kind.follows()
            .and_then(|parent| self.owner_thinking(parent))
            .unwrap_or_else(|| self.config_thinking(kind))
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

    /// The owner picks how long jobs of `kind` think; `None` goes back to the level
    /// of the job it follows, else the config's.
    pub async fn set_job_thinking(
        &self,
        user: &User,
        kind: ModelUse,
        thinking: Option<ReasoningLevel>,
    ) -> Result<OwnerModels, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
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
        let listed = self.catalog.models(self, false).await;

        OwnerModelChoices {
            models: listed.as_deref().map(model_choices).unwrap_or_default(),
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

        let kind = TurnKind::try_from(kind)?;
        let model = model.map(openrouter_model).transpose()?;

        if let Some(model) = &model {
            self.check_listed(model).await?;
            self.probe(model, user).await?;
        }

        let id = model.as_ref().map(ToString::to_string);
        self.store
            .set_owner_model(kind, id.as_deref(), user.id())
            .await?;
        log::info!("owner picked a model; user={user} kind={kind:?} model={id:?}");
        self.picked_mut(|picked| picked.set(kind, model));
        Ok(self.owner_models(user).await?)
    }

    /// Refuses a model OpenRouter does not list. A provider that lists nothing lets it
    /// through, and a turn on it says what went wrong.
    async fn check_listed(&self, model: &Model) -> Result<(), ApiError> {
        let listed = match self.catalog.models(self, false).await {
            Some(listed) if listed.iter().any(|info| info.id == model.name()) => Some(listed),
            // A model listed since the cached list was fetched.
            _ => self.catalog.models(self, true).await,
        };
        let Some(listed) = listed else {
            log::warn!("the provider lists no models; not checking model={model}");
            return Ok(());
        };

        if listed.iter().any(|info| info.id == model.name()) {
            return Ok(());
        }

        Err(ApiError::bad_request(format!(
            "OpenRouter has no model \"{}\". Check the id on openrouter.ai/models.",
            model.name()
        )))
    }
}

impl App {
    /// The owner tries `model` with a one-token request, as a pick would.
    pub async fn test_owner_model(&self, user: &User, model: &str) -> Result<ModelTest, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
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

    /// Refuses `model` when it fails a one-token request.
    async fn probe(&self, model: &Model, user: &User) -> Result<(), ApiError> {
        self.try_model(model, user)
            .await
            .map(drop)
            .map_err(ApiError::bad_request)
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
