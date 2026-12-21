//! The app catalog as one user sees it: built-in OAuth MCP apps and custom MCP servers.

use super::User;
use crate::{
    apps::{CATALOG, catalog_app, custom_mcp, internal, mcp_app, permissions::ToolSlug},
    protocol::{ApiError, AppAccount, AppIntegration, AppKind, ConnectLink},
    store::Feed,
};
use anyhow::Result;
use flashmind::types::Tool;
use std::{collections::HashSet, sync::Arc};

/// Curated catalog tools for a user (empty now that apps connect via MCP).
#[derive(Default)]
pub struct AppTools {
    pub tools: Vec<Arc<dyn Tool>>,
    pub(crate) hinted: HashSet<ToolSlug>,
}

impl User {
    /// Curated non-MCP tools for the user (none; apps connect via MCP).
    pub async fn app_tools(&self) -> AppTools {
        AppTools::default()
    }

    /// Curated non-MCP tools restricted to `allowed` (none; apps connect via MCP).
    pub async fn app_tools_for(&self, _allowed: Option<&HashSet<String>>) -> AppTools {
        AppTools::default()
    }

    /// The user's connected feeds from MCP apps (e.g. Fastmail).
    pub async fn feeds(&self) -> Vec<Feed> {
        let connected = match self.mcp_connected().await {
            Ok(servers) => servers,
            Err(error) => {
                log::warn!("apps: unable to list MCP servers: {error:#}");
                HashSet::new()
            }
        };

        Feed::ALL
            .into_iter()
            .filter(|feed| connected.contains(feed.as_ref()))
            .collect()
    }

    /// The names of the apps and custom MCP servers the user connected.
    pub async fn connected_app_names(&self) -> Vec<String> {
        let (catalog_mcp, rows) = tokio::join!(self.mcp_connected(), self.mcp_servers());
        let connected = match catalog_mcp {
            Ok(servers) => servers,
            Err(error) => {
                log::warn!("apps: unable to list MCP servers: {error:#}");
                HashSet::new()
            }
        };

        let mut names: Vec<String> = CATALOG
            .iter()
            .filter(|app| connected.contains(app.slug))
            .map(|app| app.name.to_owned())
            .collect();

        match rows {
            Ok(rows) => names.extend(
                rows.iter()
                    .filter(|row| custom_mcp::ready(row))
                    .filter_map(|row| row.custom.as_ref())
                    .map(|custom| custom.label.clone()),
            ),
            Err(error) => log::warn!("apps: unable to list added MCP servers: {error:#}"),
        }

        names
    }

    /// The app catalog with what the user connected.
    pub async fn apps(&self) -> Result<Vec<AppIntegration>, ApiError> {
        let connected_mcp = self
            .mcp_connected()
            .await
            .map_err(internal("list MCP servers"))?;
        Ok(CATALOG
            .iter()
            .map(|app| AppIntegration {
                slug: app.slug.to_owned(),
                name: app.name.to_owned(),
                description: app.description.to_owned(),
                logo_url: None,
                connected: connected_mcp.contains(app.slug),
                configured: true,
                kind: app.kind,
            })
            .collect())
    }

    /// Legacy non-MCP app connection endpoint; apps now connect via MCP.
    pub async fn connect_app(&self, slug: &str) -> Result<ConnectLink, ApiError> {
        match catalog_app(slug) {
            Some(app) if app.kind == (AppKind::Fastmail {}) => Err(ApiError::bad_request(
                "Fastmail connects through StartAppAuth with a localhost redirect.",
            )),
            _ => Err(ApiError::bad_request(
                "Connect external apps by adding them as custom MCP servers.",
            )),
        }
    }

    /// Starts OAuth for an MCP app, finished by `finish_app_auth`; `add` signs in another account.
    pub async fn start_app_auth(
        &self,
        slug: &str,
        redirect_uri: &str,
        add: bool,
    ) -> Result<ConnectLink, ApiError> {
        mcp_app(slug)?;
        let url = self.start_fastmail_auth(redirect_uri, add).await?;
        Ok(ConnectLink { url })
    }

    /// The connected accounts of an MCP app, the default first.
    pub async fn app_accounts(&self, slug: &str) -> Result<Vec<AppAccount>, ApiError> {
        mcp_app(slug)?;
        let accounts = self
            .list_fastmail_accounts()
            .await
            .map_err(internal("list MCP servers"))?;
        Ok(accounts
            .into_iter()
            .map(|account| AppAccount {
                id: account.name,
                address: account.address,
            })
            .collect())
    }

    /// Disconnects one account of an MCP app.
    pub async fn remove_app_account(&self, slug: &str, id: &str) -> Result<(), ApiError> {
        mcp_app(slug)?;
        self.remove_fastmail_account(id).await
    }

    /// Completes an MCP app login with the code the phone caught.
    pub async fn finish_app_auth(
        &self,
        slug: &str,
        code: &str,
        state: &str,
        issuer: Option<&str>,
    ) -> Result<(), ApiError> {
        mcp_app(slug)?;
        self.finish_fastmail_auth(code, state, issuer)
            .await
            .map_err(internal("finish MCP OAuth"))
    }

    pub async fn disconnect_app(&self, slug: &str) -> Result<(), ApiError> {
        if catalog_app(slug).is_some_and(|app| app.kind == (AppKind::Fastmail {})) {
            let removed = self
                .remove_fastmail()
                .await
                .map_err(internal("remove MCP server"))?;
            return if removed {
                Ok(())
            } else {
                Err(ApiError::NotFound {})
            };
        }

        Err(ApiError::bad_request("unknown app"))
    }

    /// Lets `allow` run without asking for the rest of `chat`.
    pub(crate) async fn allow_in_chat(
        &self,
        chat: uuid::Uuid,
        allow: &crate::store::ChatAllow,
    ) -> anyhow::Result<()> {
        self.store.allow_in_chat(&self.key, chat, allow).await
    }

    /// What the user allowed for the rest of `chat`.
    pub(crate) async fn chat_allows(
        &self,
        chat: uuid::Uuid,
    ) -> anyhow::Result<Vec<crate::store::ChatAllow>> {
        self.store.chat_allows(&self.key, chat).await
    }
}
