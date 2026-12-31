//! Settings > Models > Providers: how the caller's calls to each model the
//! server runs for them pick among OpenRouter's providers. Routing is kept
//! per model, so use cases on one model share it.

use crate::app::{App, TurnKind};
use crate::{
    account::user::User,
    agent::{
        direct::DirectService,
        routing::{self, endpoints},
    },
    protocol::{
        ApiError, ModelEndpoint, ModelPrivacy, ModelPurpose, ModelUse, ProviderRouting,
        ProviderRoutingSettings, RoutedModel, RoutedModels,
    },
};
use anyhow::Result;
use flashmind::types::Model;

/// A model the server runs work beside the chats on, such as event triage,
/// as the config names it.
#[derive(Debug, Clone)]
pub struct BackgroundModel {
    /// What the work is, such as `Event triage`.
    pub label: &'static str,
    /// The job whose pick it runs on.
    pub job: ModelUse,
    pub model: Model,
    /// How long it thinks with no pick.
    pub thinking: flashmind::types::ReasoningLevel,
    /// Its calls send tool definitions.
    pub tools: bool,
}

impl App {
    /// Every model the server calls for `user`, one entry per use case,
    /// and who served each over the last 24 hours.
    pub async fn routed_models(&self, user: &User) -> Result<RoutedModels> {
        Ok(RoutedModels {
            uses: self.model_uses(user).await?,
            served: self.store.served_last_day(user.id()).await?,
        })
    }

    /// One entry per use case: every job, the config's work beside the chats on the
    /// model its job's pick sets, and memory embeddings. Each model a job runs on gets
    /// a hosts card from it.
    async fn model_uses(&self, user: &User) -> Result<Vec<RoutedModel>> {
        let mut uses: Vec<(ModelPurpose, String, Model, bool)> = [
            (ModelPurpose::Chat, "Chat", TurnKind::Chat),
            (ModelPurpose::Chat, "Sub-agents", TurnKind::SubAgents),
            (ModelPurpose::Live, "Live voice", TurnKind::Voice),
            (
                ModelPurpose::Background,
                "Memory keeper",
                TurnKind::Background,
            ),
        ]
        .into_iter()
        .map(|(purpose, label, kind)| {
            (
                purpose,
                label.to_owned(),
                self.model_for(user.id(), kind),
                true,
            )
        })
        .collect();

        for config in &self.background_models {
            let model = TurnKind::try_from(config.job).ok().map_or_else(
                || config.model.clone(),
                |kind| self.model_for(user.id(), kind),
            );
            uses.push((
                ModelPurpose::Background,
                config.label.to_owned(),
                model,
                config.tools,
            ));
        }

        uses.push((
            ModelPurpose::Background,
            "Small helpers".to_owned(),
            self.model_for(user.id(), TurnKind::Helpers),
            false,
        ));
        let catalog = self.catalog.models(self, user.id(), false).await;
        let name_of = |id: &str| {
            catalog
                .iter()
                .flat_map(|models| models.iter())
                .find(|info| info.id == id)
                .and_then(|info| info.name.clone())
                .unwrap_or_else(|| id.to_owned())
        };
        let mut routed: Vec<RoutedModel> = uses
            .into_iter()
            .filter(|(_, _, model, _)| {
                model.provider != flashmind::types::Provider::OpenAi
                    && DirectService::of(model).is_none()
            })
            .map(|(purpose, label, model, tools)| RoutedModel {
                purpose,
                label,
                name: name_of(model.name()),
                model: model.name().to_owned(),
                tools,
            })
            .collect();

        if user
            .memory_capabilities()
            .await
            .is_ok_and(|cap| cap.embedding_models)
        {
            let embeddings = user.embedding_settings().await?;
            if !embeddings.models.is_empty() {
                let label_of = |id: &str| {
                    embeddings
                        .models
                        .iter()
                        .find(|choice| choice.id == id)
                        .map_or_else(|| id.to_owned(), |choice| choice.label.clone())
                };
                // A model on its maker's own key takes no OpenRouter routing.
                let routes = |id: &str| {
                    embeddings
                        .models
                        .iter()
                        .any(|choice| choice.id == id && !choice.direct)
                };

                if routes(&embeddings.current) {
                    routed.push(RoutedModel {
                        purpose: ModelPurpose::Embeddings,
                        label: "Memory search".to_owned(),
                        name: label_of(&embeddings.current),
                        model: embeddings.current.clone(),
                        tools: false,
                    });
                }

                if let Some(moving) = &embeddings.moving
                    && moving.to != embeddings.current
                    && routes(&moving.to)
                {
                    routed.push(RoutedModel {
                        purpose: ModelPurpose::Embeddings,
                        label: "Memory search (moving to)".to_owned(),
                        name: label_of(&moving.to),
                        model: moving.to.clone(),
                        tools: false,
                    });
                }
            }
        }

        Ok(routed)
    }

    /// The routing of `model` (the chat model with none) as `user` sees it.
    pub async fn provider_routing(
        &self,
        user: &User,
        model: Option<&str>,
    ) -> Result<ProviderRoutingSettings, ApiError> {
        let id = self.routed_model(user, model)?;
        let mut server = routing::from_preferences(&self.server_routing(&id));
        let mut saved = self.store.provider_routing(user.id(), &id).await?;

        // Calls go out with the privacy saved for every model, so each shows it.
        if let Some(privacy) = self.store.model_privacy(user.id()).await? {
            server.zdr = Some(privacy.zdr);

            if let Some(saved) = &mut saved {
                saved.zdr = Some(privacy.zdr);
            }
        }

        Ok(ProviderRoutingSettings {
            model: id,
            saved: saved.is_some(),
            routing: saved.unwrap_or_else(|| server.clone()),
            server,
        })
    }

    /// Saves `user`'s routing of `model` (the chat model with none), or with
    /// none goes back to the server's; `BadRequest` says why one cannot be saved.
    pub async fn set_provider_routing(
        &self,
        user: &User,
        model: Option<&str>,
        routing: Option<ProviderRouting>,
    ) -> Result<ProviderRoutingSettings, ApiError> {
        if let Some(refusal) = routing.as_ref().and_then(routing::refusal) {
            return Err(ApiError::bad_request(refusal));
        }

        let id = self.routed_model(user, model)?;
        self.store
            .set_provider_routing(user.id(), &id, routing.as_ref())
            .await?;
        self.provider_routing(user, Some(&id)).await
    }

    /// What `user` asks of every OpenRouter provider: their own, else the server's.
    pub async fn model_privacy(&self, user: &User) -> Result<ModelPrivacy, ApiError> {
        let saved = self.store.model_privacy(user.id()).await?;

        Ok(saved.unwrap_or_else(|| {
            self.llm
                .provider_preferences
                .as_ref()
                .map(routing::privacy)
                .unwrap_or(ModelPrivacy {
                    zdr: false,
                    deny_data_collection: false,
                })
        }))
    }

    /// Saves what `user` asks of every OpenRouter provider.
    pub async fn set_model_privacy(
        &self,
        user: &User,
        privacy: ModelPrivacy,
    ) -> Result<ModelPrivacy, ApiError> {
        self.store.set_model_privacy(user.id(), privacy).await?;
        self.model_privacy(user).await
    }

    /// The OpenRouter endpoints serving `model` (the chat model with none).
    pub async fn model_endpoints(
        &self,
        user: &User,
        model: Option<&str>,
    ) -> Result<Vec<ModelEndpoint>, ApiError> {
        let id = self.routed_model(user, model)?;

        endpoints::fetch(&id).await.map_err(|error| {
            log::warn!("unable to list the model's endpoints: {error:#}");
            ApiError::bad_request(format!(
                "OpenRouter's providers for {id} could not be read."
            ))
        })
    }

    /// `model` when it reads as an OpenRouter id, such as `vendor/model`,
    /// else `BadRequest`; the chat model with none. Only such ids reach
    /// OpenRouter's URLs.
    fn routed_model(&self, user: &User, model: Option<&str>) -> Result<String, ApiError> {
        let Some(model) = model else {
            return Ok(self.model_for(user.id(), TurnKind::Chat).name().to_owned());
        };

        if is_model_id(model) {
            Ok(model.to_owned())
        } else {
            Err(ApiError::bad_request(format!(
                "\"{model}\" is not an OpenRouter model id."
            )))
        }
    }

    /// The server's routing for model `id`: its own from the config, else
    /// the server's default, which keeps to zero data retention.
    fn server_routing(&self, id: &str) -> flashmind::types::ProviderPreferences {
        format!("openrouter:{id}")
            .parse::<Model>()
            .ok()
            .and_then(|model| self.routing_for(&model))
            .unwrap_or_default()
    }
}

/// Whether `id` reads as an OpenRouter model id: a vendor and a model of
/// letters, digits, `.`, `-` and `_`, the model also `:` for a variant.
pub(crate) fn is_model_id(id: &str) -> bool {
    let Some((vendor, model)) = id.split_once('/') else {
        return false;
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');

    id.len() <= 200
        && !vendor.is_empty()
        && !model.is_empty()
        && !vendor.starts_with('.')
        && !model.starts_with('.')
        && vendor.chars().all(plain)
        && model.chars().all(|c| plain(c) || c == ':')
}
