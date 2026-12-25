//! The user's own Firecrawl key, used for their chats before the server's.

use super::{User, apps::key_last4};
use crate::{
    app::clean_key,
    apps::internal,
    protocol::{ApiError, FirecrawlIntegration},
    tools::search::SearchTool,
};
use anyhow::Result;
use secrecy::{ExposeSecret, SecretString};
use std::sync::Arc;

/// Provider name in `user_integrations` for a user's Firecrawl key.
const PROVIDER: &str = "firecrawl";

impl User {
    /// Search on the user's own Firecrawl key; `None` when they saved none, or it does not open.
    pub(crate) async fn firecrawl(&self) -> Option<Arc<SearchTool>> {
        let mut slot = self.user_firecrawl.lock().await;

        if let Some(cached) = slot.as_ref() {
            return cached.clone();
        }

        match self.saved_firecrawl().await {
            Ok(loaded) => {
                *slot = Some(loaded.clone());
                loaded
            }
            // Not kept, so the next turn reads it again.
            Err(error) => {
                log::warn!("unable to open the user's Firecrawl key: {error:#}; user={self}");
                None
            }
        }
    }

    async fn saved_firecrawl(&self) -> Result<Option<Arc<SearchTool>>> {
        let saved = self
            .store
            .get_integration(&self.key, &self.credential_key, PROVIDER)
            .await?;

        saved
            .map(|(key, _)| SearchTool::new(key.expose_secret().to_owned()).map(Arc::new))
            .transpose()
    }

    /// Whether the user saved a Firecrawl key. `server_key` says whether the server has one.
    pub async fn firecrawl_integration(
        &self,
        server_key: bool,
    ) -> Result<FirecrawlIntegration, ApiError> {
        let last4 = self
            .store
            .get_integration_last4(&self.key, PROVIDER)
            .await
            .map_err(internal("read the Firecrawl key"))?;

        Ok(FirecrawlIntegration {
            user_key: last4.is_some(),
            server_key,
            last4,
        })
    }

    /// Saves the user's own Firecrawl key once Firecrawl accepts it, or removes it.
    pub async fn set_firecrawl_key(&self, api_key: Option<SecretString>) -> Result<(), ApiError> {
        let Some(raw) = api_key else {
            let mut slot = self.user_firecrawl.lock().await;
            self.store
                .delete_integration(&self.key, PROVIDER)
                .await
                .map_err(internal("remove the Firecrawl key"))?;
            *slot = Some(None);
            log::info!("the user removed their Firecrawl key; user={self}");
            return Ok(());
        };

        let key = clean_key(&raw)?;
        let search = SearchTool::new(key.expose_secret().to_owned())
            .map_err(internal("use the Firecrawl key"))?;
        self.keep_firecrawl(search).await
    }

    /// Saves the key of `search`, once Firecrawl accepts it.
    async fn keep_firecrawl(&self, search: SearchTool) -> Result<(), ApiError> {
        match search.verify_key().await {
            Ok(true) => {}
            Ok(false) => {
                return Err(ApiError::bad_request("Firecrawl rejected that API key."));
            }
            Err(error) => {
                log::warn!("unable to verify a Firecrawl key: {error:#}; user={self}");
                return Err(ApiError::bad_request(
                    "Could not check that API key with Firecrawl. Try again in a moment.",
                ));
            }
        }

        let mut slot = self.user_firecrawl.lock().await;
        self.store
            .save_integration(
                &self.key,
                &self.credential_key,
                PROVIDER,
                search.key(),
                &key_last4(search.key().expose_secret()),
            )
            .await
            .map_err(internal("save the Firecrawl key"))?;
        *slot = Some(Some(Arc::new(search)));
        log::info!("the user saved their own Firecrawl key; user={self}");
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/account_user_firecrawl.rs"]
mod tests;
