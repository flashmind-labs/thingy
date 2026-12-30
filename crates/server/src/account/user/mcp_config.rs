//! The MCP servers the user saved and their credentials.

use super::User;
use crate::{
    apps::permissions::Rules,
    store::{AppPermissionRow, McpServerRow},
};
use anyhow::Result;
use serde_json::Value;

impl User {
    /// The user's server-managed MCP servers.
    pub async fn mcp_servers(&self) -> Result<Vec<McpServerRow>> {
        self.store.mcp_servers(&self.key).await
    }

    /// Saves a server's config; credentials are untouched, so it cannot roll back a rotated token.
    pub async fn save_mcp_config(&self, name: &str, config: Value) -> Result<()> {
        self.store.save_mcp_config(&self.key, name, config).await
    }

    /// Saves a server's OAuth credentials; `Value::Null` clears them.
    pub async fn save_mcp_credentials(&self, name: &str, credentials: Value) -> Result<()> {
        self.store
            .save_mcp_credentials(&self.key, name, credentials)
            .await
    }

    /// What Thingy may do in each app, including any linked local desktop MCPs.
    pub(crate) async fn app_rules(&self) -> Result<Rules> {
        let mut rows = self.store.app_permissions(&self.key).await?;
        rows.retain(|row| !crate::protocol::desktop::is_local_mcp(&row.app));
        rows.extend(self.desktops.local_mcp_rules_of(self.id()));
        Ok(Rules::from(rows))
    }

    pub(crate) async fn save_app_permissions(&self, row: &AppPermissionRow) -> Result<()> {
        self.store.save_app_permissions(&self.key, row).await
    }

    /// Deletes a saved MCP server; `false` when the user had none by that name.
    pub async fn delete_mcp_server(&self, name: &str) -> Result<bool> {
        self.store.delete_mcp_server(&self.key, name).await
    }
}
