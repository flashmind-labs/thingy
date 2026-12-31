//! The owner's Cloudflare, which publishes the server.

use super::{super::User, FLOW_TTL, state_of};
use crate::{
    apps::{
        cloudflare::{ASSISTANT, CloudflareError},
        custom_mcp::{offered, server_tools},
        internal,
        mcp::{CLOUDFLARE, check_redirect, lost_login},
        permissions::ServerTool,
    },
    protocol::{ApiError, PermissionLevel, ProviderAuthStart},
    store::AppPermissionRow,
};
use anyhow::{Context, Result};
use flashmind::tools::mcp::McpToolCallResult;
use serde_json::{Value, json};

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
        Ok(ProviderAuthStart {
            auth_url,
            state,
            user_code: None,
        })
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
        self.let_assistant_use_cloudflare(false).await?;
        self.remove_mcp(CLOUDFLARE).await.map(drop)
    }

    /// Whether the assistant gets Cloudflare's tools: the owner is signed in and turned them on.
    pub(crate) async fn assistant_has_cloudflare(&self) -> Result<bool> {
        Ok(self.store.cloudflare_assistant().await? && self.has_cloudflare().await?)
    }

    /// The tools the assistant gets, for Settings; none to list while it may not use them.
    pub(super) async fn cloudflare_tools(&self) -> Result<Vec<ServerTool>, ApiError> {
        if !self.assistant_has_cloudflare().await? {
            return Err(ApiError::NotFound {});
        }

        let rows = self.mcp_servers().await?;
        let row = rows
            .iter()
            .find(|row| row.name == CLOUDFLARE)
            .ok_or(ApiError::NotFound {})?;
        Ok(server_tools(ASSISTANT, &offered(row).tools))
    }

    /// Gives the assistant Cloudflare's tools or takes them away, with what it was always
    /// allowed to do there.
    pub(crate) async fn let_assistant_use_cloudflare(&self, on: bool) -> Result<()> {
        self.store.set_cloudflare_assistant(on, self.id()).await?;

        if on {
            return Ok(());
        }

        self.save_app_permissions(&AppPermissionRow {
            app: ASSISTANT.to_owned(),
            level: PermissionLevel::Ask {},
            allowed: Vec::new(),
        })
        .await
    }

    /// Calls `tool` for the assistant, whose errors it reads whole.
    pub(crate) async fn call_cloudflare(
        &self,
        tool: &str,
        arguments: Value,
    ) -> Result<McpToolCallResult> {
        self.call_mcp_server(CLOUDFLARE, tool, arguments).await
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
