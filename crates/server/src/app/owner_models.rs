//! The models the owner picks for the assistant's chats and spoken turns, over the config's.
//! Kept in `server_settings`, so a pick outlives restarts and the read-only config.

use super::{App, TurnKind};
use crate::{
    account::user::User,
    protocol::{ApiError, ModelSetting, ModelUse, OwnerModels},
};
use anyhow::Result;
use flashmind::types::Model;
use std::sync::PoisonError;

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
        let Some(listed) = self.provider.list_models().await else {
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

#[cfg(test)]
#[path = "../tests/app_owner_models.rs"]
mod tests;
