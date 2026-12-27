//! The owner's Cloudflare, which publishes the server.

use super::{super::User, FLOW_TTL, state_of};
use crate::{
    apps::{
        cloudflare::CloudflareError,
        internal,
        mcp::{CLOUDFLARE, check_redirect, lost_login},
    },
    protocol::{ApiError, ProviderAuthStart},
};
use anyhow::{Context, Result};
use serde_json::json;

impl User {
    pub(crate) async fn has_cloudflare(&self) -> Result<bool> {
        Ok(self.mcp_credentials(CLOUDFLARE).await?.is_some())
    }

    /// Starts a sign-in that comes back to `redirect_uri`.
    pub(crate) async fn start_cloudflare_auth(
        &self,
        redirect_uri: &str,
    ) -> Result<ProviderAuthStart, ApiError> {
        check_redirect(redirect_uri).map_err(|error| ApiError::bad_request(error.to_string()))?;
        let auth_url = self
            .start_preset_auth(CLOUDFLARE.to_owned(), redirect_uri)
            .await
            .map_err(internal("start the Cloudflare sign-in"))?;
        let state = state_of(&auth_url).ok_or(ApiError::Internal {})?;
        Ok(ProviderAuthStart { auth_url, state })
    }

    /// Exchanges the redirect's code and connects.
    pub(crate) async fn finish_cloudflare_auth(
        &self,
        code: &str,
        state: &str,
        issuer: Option<&str>,
    ) -> Result<()> {
        self.mcp_flows
            .lock()
            .ok()
            .and_then(|mut flows| flows.remove(state))
            .filter(|flow| flow.server == CLOUDFLARE && flow.started.elapsed() < FLOW_TTL)
            .context("no such sign-in")?;
        let registry = self.mcp_registry().await;
        let completed = registry.complete_auth(CLOUDFLARE, code, state, issuer);
        self.mcp.bounded(&registry, CLOUDFLARE, completed).await
    }

    pub(crate) async fn remove_cloudflare_login(&self) -> Result<()> {
        self.remove_mcp(CLOUDFLARE).await.map(drop)
    }

    /// Runs the script `code` with the owner's access and gives back what it returns.
    pub(crate) async fn run_on_cloudflare(&self, code: &str) -> Result<String, CloudflareError> {
        let arguments = json!({"code": code, "truncate": false});
        let result = self
            .call_mcp_content(CLOUDFLARE, "execute", arguments)
            .await
            .map_err(|error| match lost_login(&error) {
                true => CloudflareError::SignedOut,
                false => {
                    log::warn!("cloudflare: a call failed: {error:#}");
                    CloudflareError::Unreachable(error)
                }
            })?;
        Ok(result
            .content
            .iter()
            .filter_map(|content| content.as_text())
            .collect())
    }
}
