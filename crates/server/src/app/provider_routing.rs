//! Settings > Models > Providers: how the caller's calls to the chat model
//! pick among OpenRouter's providers.

use super::{App, TurnKind};
use crate::{
    account::user::User,
    agent::routing::{self, endpoints},
    protocol::{ApiError, ModelEndpoint, ProviderRouting, ProviderRoutingSettings},
};
use anyhow::Result;

impl App {
    /// The routing of the chat model as `user` sees it.
    pub async fn provider_routing(&self, user: &User) -> Result<ProviderRoutingSettings> {
        let model = self.model_for(TurnKind::Chat);
        let id = model.name();
        let server = self
            .routing_for(&model)
            .map(|routing| routing::from_preferences(&routing))
            .unwrap_or_default();
        let saved = self.store.provider_routing(user.id(), id).await?;

        Ok(ProviderRoutingSettings {
            model: id.to_owned(),
            saved: saved.is_some(),
            routing: saved.unwrap_or_else(|| server.clone()),
            server,
        })
    }

    /// Saves `user`'s routing of the chat model, or with none goes back to
    /// the server's; `BadRequest` says why one cannot be saved.
    pub async fn set_provider_routing(
        &self,
        user: &User,
        routing: Option<ProviderRouting>,
    ) -> Result<ProviderRoutingSettings, ApiError> {
        if let Some(refusal) = routing.as_ref().and_then(routing::refusal) {
            return Err(ApiError::bad_request(refusal));
        }

        let model = self.model_for(TurnKind::Chat);
        self.store
            .set_provider_routing(user.id(), model.name(), routing.as_ref())
            .await?;
        Ok(self.provider_routing(user).await?)
    }

    /// The OpenRouter endpoints serving the chat model.
    pub async fn chat_model_endpoints(&self) -> Result<Vec<ModelEndpoint>, ApiError> {
        let model = self.model_for(TurnKind::Chat);
        endpoints::fetch(model.name()).await.map_err(|error| {
            log::warn!("unable to list the model's endpoints: {error:#}");
            ApiError::bad_request(format!(
                "OpenRouter's providers for {} could not be read.",
                model.name()
            ))
        })
    }
}

#[cfg(test)]
#[path = "../tests/app_provider_routing.rs"]
mod tests;
