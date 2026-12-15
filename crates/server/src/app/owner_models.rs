//! The models the owner picks for the assistant's chats and spoken turns, over the config's.
//! Kept in `server_settings`, so a pick outlives restarts and the read-only config.

use super::{
    App, TurnKind,
    run::{failure_message, provider_status},
};
use crate::{
    AsyncMutex,
    account::user::User,
    agent::models::per_million,
    protocol::{ApiError, ModelChoiceInfo, ModelSetting, ModelUse, OwnerModelChoices, OwnerModels},
};
use anyhow::Result;
use flashmind::types::{
    CompletionRequest, Message, Model, ModelCategory, ModelInfo, ReasoningLevel, SamplingParams,
    ToolDefinition,
};
use futures::StreamExt;
use std::{
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

/// How long OpenRouter's list of models is kept before it is fetched again.
const CATALOG_FOR: Duration = Duration::from_secs(60 * 60);

/// How long the one-token check of a picked model may take, inside the app's wait for an answer.
const PROBE_TIMEOUT: Duration = Duration::from_secs(25);

/// OpenRouter models worth trying, fastest first by time to the first token.
const SUGGESTED: [&str; 6] = [
    "deepseek/deepseek-v4.1-flash-1214",
    "minimax/minimax-m3.1-flash",
    "xiaomi/mimo-v2.6-flash",
    "anthropic/claude-haiku-5.5",
    "thinkingmachines/inkling-2-mini",
    "google/gemini-3.8-flash",
];

/// The owner's picks; `None` runs on the config's model.
#[derive(Debug, Default)]
pub(super) struct Picked {
    chat: Option<Model>,
    voice: Option<Model>,
}

impl Picked {
    pub(super) fn get(&self, kind: TurnKind) -> Option<&Model> {
        match kind {
            TurnKind::Chat => self.chat.as_ref(),
            TurnKind::Voice => self.voice.as_ref(),
        }
    }

    fn set(&mut self, kind: TurnKind, model: Option<Model>) {
        match kind {
            TurnKind::Chat => self.chat = model,
            TurnKind::Voice => self.voice = model,
        }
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
    async fn models(&self, app: &App, fresh: bool) -> Option<Arc<[ModelInfo]>> {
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
            suggested: SUGGESTED.contains(&info.id.as_str()),
        })
        .collect();
    let rank = |id: &str| SUGGESTED.iter().position(|&suggested| suggested == id);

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
            ModelUse::Unknown => Err(ApiError::bad_request("unknown kind of turn")),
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
            SUGGESTED[0]
        )));
    }

    format!("openrouter:{id}")
        .parse()
        .map_err(|_| ApiError::bad_request(format!("\"{id}\" is not an OpenRouter model id")))
}

impl App {
    /// Reads the owner's picks, once at start.
    pub async fn load_owner_models(&self) -> Result<()> {
        for kind in [TurnKind::Chat, TurnKind::Voice] {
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

    fn picked_mut(&self, change: impl FnOnce(&mut Picked)) {
        change(&mut self.picked.write().unwrap_or_else(PoisonError::into_inner));
    }

    /// The config's model for turns of `kind`.
    pub(super) fn config_model(&self, kind: TurnKind) -> Model {
        match kind {
            TurnKind::Chat => self.models.default_model().clone(),
            TurnKind::Voice => self.voice.config().turn_model.clone(),
        }
    }

    /// Whether `user` owns this assistant: the owner of a single-user server. A server for
    /// many has no owner, so nobody there picks models.
    async fn is_owner(&self, user: &User) -> Result<bool> {
        Ok(self.instance_owner().await?.as_deref() == Some(user.id()))
    }

    /// The models the assistant runs on, as `user` sees them.
    pub async fn owner_models(&self, user: &User) -> Result<OwnerModels> {
        let setting = |kind| ModelSetting {
            model: self.model_for(kind).name().to_owned(),
            default: self.config_model(kind).name().to_owned(),
            picked: self.owner_pick(kind).is_some(),
        };
        Ok(OwnerModels {
            can_change: self.is_owner(user).await?,
            chat: setting(TurnKind::Chat),
            voice: setting(TurnKind::Voice),
            suggested: SUGGESTED.iter().map(|&id| id.to_owned()).collect(),
        })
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
    /// Asks `model` for one token with one tool, routed as the assistant's turns are, so
    /// a model with no endpoint that keeps to the privacy settings is refused up front.
    async fn probe(&self, model: &Model, user: &User) -> Result<(), ApiError> {
        let request = CompletionRequest {
            model: model.clone(),
            messages: vec![Message::user("Say hi.".to_owned())],
            tools: vec![ToolDefinition {
                name: "noop".into(),
                description: "Does nothing.".into(),
                parameters: serde_json::json!({ "type": "object", "properties": {} }),
            }],
            max_tokens: Some(1),
            reasoning: ReasoningLevel::Off,
            sampling: SamplingParams::default(),
            modalities: Vec::new(),
            audio_config: None,
            image_config: None,
            user: Some(user.id().to_owned()),
            provider_preferences: self.routing_for(model),
            session_id: None,
        };
        let mut stream = self.provider.complete(request);
        let drained = tokio::time::timeout(PROBE_TIMEOUT, async {
            while let Some(event) = stream.next().await {
                event?;
            }

            anyhow::Ok(())
        })
        .await;

        match drained {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => {
                let error = format!("{error:#}");
                log::warn!("a picked model failed its check; model={model} error={error}");
                Err(ApiError::bad_request(probe_failure(model, &error)))
            }
            Err(_) => Err(ApiError::bad_request(format!(
                "{} does not work here: it did not answer within {} seconds.",
                model.name(),
                PROBE_TIMEOUT.as_secs()
            ))),
        }
    }
}

#[cfg(test)]
#[path = "../tests/app_owner_models.rs"]
mod tests;
