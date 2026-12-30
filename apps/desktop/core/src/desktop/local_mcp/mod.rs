//! Local MCP servers saved on this computer in `local_mcp.json` and bridged
//! over the desktop link while this computer is connected.

mod connect;
mod store;

use secrecy::SecretString;
use std::{path::PathBuf, sync::Arc};
use thingy_proto::{
    McpAuth, McpCallback, McpConnect, McpServer, McpTools, McpTransport, PermissionLevel,
    SecretText,
    desktop::{LocalMcpContent, LocalMcpServer},
};
use tokio::sync::watch;

use crate::{
    error::{DesktopError, Result},
    settings::apps::{PermissionsView, ToolsView},
};

pub use store::{
    LOCAL_LABEL_MAX, LocalTransport, SavedAuth, SavedHeader, check_proxy_url, check_url,
    local_server_id, tool_name,
};

/// Manages the local MCP servers stored on this computer and their live
/// connections.
#[derive(Clone)]
pub struct LocalMcp {
    inner: Arc<connect::Manager>,
}

impl LocalMcp {
    /// Loads saved local MCP servers from `path` (`local_mcp.json`).
    pub fn load(path: PathBuf) -> Self {
        Self {
            inner: connect::Manager::load(Some(path)),
        }
    }

    /// An in-memory empty manager that writes nothing to disk, for tests.
    pub fn empty() -> Self {
        Self {
            inner: connect::Manager::load(None),
        }
    }

    /// Lists all local MCP servers saved on this computer.
    pub fn list(&self) -> Vec<McpServer> {
        self.inner.list()
    }

    /// The advertised summary of ready local MCP servers for `Push::LocalMcp`.
    pub fn pushed(&self) -> Vec<LocalMcpServer> {
        self.inner.pushed()
    }

    /// Subscribes to changes in [`Self::pushed`].
    pub fn subscribe_pushed(&self) -> watch::Receiver<Vec<LocalMcpServer>> {
        self.inner.subscribe_pushed()
    }

    /// Whether any local MCP server is currently saved and connected.
    pub fn has_pushed(&self) -> bool {
        !self.inner.pushed().is_empty()
    }

    /// Adds a local MCP server and connects it, or starts its browser sign-in
    /// back to `redirect_uri`.
    pub async fn add(
        &self,
        name: String,
        transport: McpTransport,
        redirect_uri: Option<String>,
    ) -> Result<McpConnect> {
        self.inner.add(name, transport, redirect_uri).await
    }

    /// Reconnects local server `id` and refreshes its tool list.
    pub async fn reconnect(&self, id: &str, redirect_uri: Option<String>) -> Result<McpConnect> {
        self.inner.reconnect(id, redirect_uri).await
    }

    /// Completes a local OAuth sign-in started for one of this computer's
    /// local HTTP MCP servers.
    pub async fn finish_sign_in(&self, callback: McpCallback) -> Result<()> {
        self.inner.finish_sign_in(callback).await
    }

    /// Whether `state` belongs to a pending local MCP OAuth sign-in.
    pub fn has_pending_sign_in(&self, state: &str) -> bool {
        self.inner.has_pending_sign_in(state)
    }

    /// Updates how local HTTP server `id` signs in, then reconnects it.
    pub async fn set_auth(
        &self,
        id: &str,
        auth: McpAuth,
        redirect_uri: Option<String>,
    ) -> Result<McpConnect> {
        self.inner.set_auth(id, auth, redirect_uri).await
    }

    /// Updates the custom proxy URL of local HTTP server `id`, then reconnects.
    pub async fn set_proxy(&self, id: &str, proxy: Option<SecretText>) -> Result<McpServer> {
        let proxy = proxy
            .map(|text| {
                let raw = text.expose().trim().to_owned();
                check_proxy_url(&raw)?;
                Ok::<_, DesktopError>(SecretString::from(raw))
            })
            .transpose()?;
        self.inner.set_proxy(id, proxy).await
    }

    /// Renames local server `id`.
    pub fn rename(&self, id: &str, name: &str) -> Result<McpServer> {
        self.inner.rename(id, name)
    }

    /// Removes local server `id` and closes its live connection.
    pub async fn remove(&self, id: &str) -> Result<()> {
        self.inner.remove(id).await
    }

    /// Lists every tool of local server `id` and whether each is enabled.
    pub fn list_tools(&self, id: &str) -> Result<McpTools> {
        self.inner.list_tools(id)
    }

    /// Enables or disables `tool` on local server `id`.
    pub fn set_tool(&self, id: &str, tool: &str, enabled: bool) -> Result<McpTools> {
        self.inner.set_tool(id, tool, enabled)
    }

    /// Lists local server `id`'s tools grouped with their permission states.
    pub fn app_tools(&self, id: &str) -> Result<ToolsView> {
        self.inner.app_tools(id)
    }

    /// Lists local server `id`'s acting tools and permission level.
    pub fn app_permissions(&self, id: &str) -> Result<PermissionsView> {
        self.inner.app_permissions(id)
    }

    /// Saves local server `id`'s permission level (`ask`, `allow` or `read`)
    /// and allowed acting tools.
    pub fn set_permissions(&self, id: &str, level: &str, allowed: Vec<String>) -> Result<()> {
        let parsed = level
            .parse::<PermissionLevel>()
            .map_err(|_| DesktopError::BadRequest("Invalid permission level.".into()))?;
        self.inner.set_permissions(id, parsed, allowed)
    }

    /// Marks `tool` (uppercase agent tool name) as always allowed on local
    /// server `id`.
    pub fn allow_tool(&self, id: &str, tool: &str) -> std::result::Result<(), String> {
        self.inner.allow_tool(id, tool)
    }

    /// Calls `tool` on local server `id` with JSON-encoded `arguments_json`.
    pub async fn call(
        &self,
        id: &str,
        tool: &str,
        arguments_json: &str,
    ) -> std::result::Result<(Vec<LocalMcpContent>, bool), String> {
        self.inner.call(id, tool, arguments_json).await
    }

    /// Closes all live local MCP connections and stops their child processes.
    pub async fn stop_all(&self) {
        self.inner.stop_all().await;
    }
}
