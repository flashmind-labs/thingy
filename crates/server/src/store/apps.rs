//! Per-user app settings: server-managed MCP servers and app permissions.

use super::Store;
use crate::{
    account::{
        credentials::{CredentialKey, IntegrationOwner},
        user::UserKey,
    },
    apps::custom_mcp::Transport,
    protocol::PermissionLevel,
};
use anyhow::Result;
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use sqlx::{PgConnection, Row};

/// One row of `app_permissions`.
pub(crate) struct AppPermissionRow {
    pub(crate) app: String,
    pub(crate) level: PermissionLevel,
    pub(crate) allowed: Vec<String>,
}

/// One row of `mcp_servers`.
pub struct McpServerRow {
    pub name: String,
    pub config: Value,
    pub credentials: Option<Value>,
    /// Set for a server the user added by URL.
    pub custom: Option<CustomMcp>,
    /// The account's address, for a Fastmail account once it is known.
    pub address: Option<String>,
}

/// What the user gave for a server they added, and whether it signs in.
#[derive(Debug, Clone)]
pub struct CustomMcp {
    pub url: String,
    pub label: String,
    pub sign_in: bool,
    /// The tools the user turned off, by server name; every other tool is on.
    pub tools_off: Vec<String>,
    /// How Thingy reaches it, with its secrets.
    pub transport: Transport,
    /// The icon of the server's site, once found.
    pub icon_url: Option<String>,
}

impl Store {
    /// The user's server-managed MCP servers.
    pub(crate) async fn mcp_servers(&self, user: &UserKey) -> Result<Vec<McpServerRow>> {
        let rows = sqlx::query(
            "SELECT name, config, credentials, url, label, sign_in, tools_off, token, icon_url,
                 transport
             FROM mcp_servers
             WHERE user_id=$1 ORDER BY created_at, name",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                let url: Option<String> = r.try_get(3)?;
                let label: Option<String> = r.try_get(4)?;
                Ok(McpServerRow {
                    name: r.try_get(0)?,
                    config: r.try_get(1)?,
                    credentials: r.try_get(2)?,
                    address: label.clone().filter(|_| url.is_none()),
                    custom: url.map(|url| {
                        let sign_in = r.try_get(5).unwrap_or(false);
                        let token = r
                            .try_get::<Option<String>, _>(7)
                            .unwrap_or(None)
                            .map(SecretString::from);
                        let stored = r.try_get::<Option<Value>, _>(9).unwrap_or(None);
                        CustomMcp {
                            label: label.unwrap_or_else(|| url.clone()),
                            url,
                            sign_in,
                            tools_off: r.try_get(6).unwrap_or_default(),
                            transport: Transport::stored(stored, token, sign_in),
                            icon_url: r.try_get(8).unwrap_or(None),
                        }
                    }),
                })
            })
            .collect()
    }

    /// Adds or renames a custom server; false when `name` belongs to a non-custom server such as Fastmail.
    pub(crate) async fn add_custom_mcp(
        &self,
        user: &UserKey,
        name: &str,
        custom: &CustomMcp,
    ) -> Result<bool> {
        let added = sqlx::query(
            "INSERT INTO mcp_servers (user_id, name, url, label, sign_in, token, icon_url,
                 transport)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (user_id, name) DO UPDATE SET url=excluded.url, label=excluded.label,
                 sign_in=excluded.sign_in, token=excluded.token, icon_url=excluded.icon_url,
                 transport=excluded.transport
             WHERE mcp_servers.url IS NOT NULL",
        )
        .bind(user.as_ref())
        .bind(name)
        .bind(&custom.url)
        .bind(&custom.label)
        .bind(custom.sign_in)
        .bind(custom.transport.bearer().map(ExposeSecret::expose_secret))
        .bind(&custom.icon_url)
        .bind(custom.transport.to_stored())
        .execute(&self.pool)
        .await?;
        Ok(added.rows_affected() > 0)
    }

    /// Saves how Thingy reaches an added server and whether it signs in,
    /// after the user changed its sign-in.
    pub(crate) async fn set_mcp_transport(
        &self,
        user: &UserKey,
        name: &str,
        transport: &Transport,
        sign_in: bool,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE mcp_servers SET transport = $3, token = $4, sign_in = $5
             WHERE user_id=$1 AND name=$2 AND url IS NOT NULL",
        )
        .bind(user.as_ref())
        .bind(name)
        .bind(transport.to_stored())
        .bind(transport.bearer().map(ExposeSecret::expose_secret))
        .bind(sign_in)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Renames an added server as the app shows it; false when the user added no server `name`.
    /// Its row name, which its tool names come from, stays.
    pub(crate) async fn set_mcp_label(
        &self,
        user: &UserKey,
        name: &str,
        label: &str,
    ) -> Result<bool> {
        let renamed = sqlx::query(
            "UPDATE mcp_servers SET label = $3 WHERE user_id=$1 AND name=$2 AND url IS NOT NULL",
        )
        .bind(user.as_ref())
        .bind(name)
        .bind(label)
        .execute(&self.pool)
        .await?;
        Ok(renamed.rows_affected() > 0)
    }

    /// Records that an added server asked to sign in.
    pub(crate) async fn set_mcp_sign_in(&self, user: &UserKey, name: &str) -> Result<()> {
        sqlx::query(
            "UPDATE mcp_servers SET sign_in = TRUE WHERE user_id=$1 AND name=$2 AND url IS NOT NULL",
        )
        .bind(user.as_ref())
        .bind(name)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Saves which tools of an added server the user turned off.
    pub(crate) async fn set_mcp_tools_off(
        &self,
        user: &UserKey,
        name: &str,
        tools_off: &[String],
    ) -> Result<()> {
        sqlx::query(
            "UPDATE mcp_servers SET tools_off = $3 WHERE user_id=$1 AND name=$2 AND url IS NOT NULL",
        )
        .bind(user.as_ref())
        .bind(name)
        .bind(tools_off)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Saves the icon chosen for an added server, over any it had.
    pub(crate) async fn set_mcp_icon(
        &self,
        user: &UserKey,
        name: &str,
        icon_url: &str,
    ) -> Result<()> {
        sqlx::query("UPDATE mcp_servers SET icon_url = $3 WHERE user_id=$1 AND name=$2")
            .bind(user.as_ref())
            .bind(name)
            .bind(icon_url)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Saves the icon found for an added server, if it still has the URL the icon is for and
    /// got no icon since the search began.
    pub(crate) async fn set_found_mcp_icon(
        &self,
        user: &UserKey,
        name: &str,
        url: &str,
        icon_url: &str,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE mcp_servers SET icon_url = $4
             WHERE user_id=$1 AND name=$2 AND url = $3 AND icon_url IS NULL",
        )
        .bind(user.as_ref())
        .bind(name)
        .bind(url)
        .bind(icon_url)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Saves or clears a catalog server's account address, kept in `label`.
    pub(crate) async fn set_mcp_address(
        &self,
        user: &UserKey,
        name: &str,
        address: Option<&str>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE mcp_servers SET label = $3 WHERE user_id=$1 AND name=$2 AND url IS NULL",
        )
        .bind(user.as_ref())
        .bind(name)
        .bind(address)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Saves a server's config but never its credentials, so a stale config cannot roll back a rotated refresh token.
    pub(crate) async fn save_mcp_config(
        &self,
        user: &UserKey,
        name: &str,
        config: Value,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO mcp_servers (user_id, name, config) VALUES ($1, $2, $3)
             ON CONFLICT (user_id, name) DO UPDATE SET config=excluded.config",
        )
        .bind(user.as_ref())
        .bind(name)
        .bind(config)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Saves a server's OAuth credentials; `Value::Null` clears them.
    pub(crate) async fn save_mcp_credentials(
        &self,
        user: &UserKey,
        name: &str,
        credentials: Value,
    ) -> Result<()> {
        let credentials = (!credentials.is_null()).then_some(credentials);
        sqlx::query(
            "INSERT INTO mcp_servers (user_id, name, credentials) VALUES ($1, $2, $3)
             ON CONFLICT (user_id, name) DO UPDATE SET credentials=excluded.credentials",
        )
        .bind(user.as_ref())
        .bind(name)
        .bind(credentials)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Every app the user set permissions for; unknown levels read as `Ask`.
    pub(crate) async fn app_permissions(&self, user: &UserKey) -> Result<Vec<AppPermissionRow>> {
        let rows = sqlx::query("SELECT app, level, allowed FROM app_permissions WHERE user_id=$1")
            .bind(user.as_ref())
            .fetch_all(&self.pool)
            .await?;
        rows.into_iter()
            .map(|r| {
                Ok(AppPermissionRow {
                    app: r.try_get(0)?,
                    level: r
                        .try_get::<&str, _>(1)?
                        .parse::<PermissionLevel>()
                        .unwrap_or(PermissionLevel::Ask {}),
                    allowed: r.try_get(2)?,
                })
            })
            .collect()
    }

    pub(crate) async fn save_app_permissions(
        &self,
        user: &UserKey,
        row: &AppPermissionRow,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO app_permissions (user_id, app, level, allowed) VALUES ($1, $2, $3, $4)
             ON CONFLICT (user_id, app) DO UPDATE SET level=excluded.level, allowed=excluded.allowed",
        )
        .bind(user.as_ref())
        .bind(&row.app)
        .bind(row.level.as_ref())
        .bind(&row.allowed)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn delete_mcp_server(&self, user: &UserKey, name: &str) -> Result<bool> {
        let deleted = sqlx::query("DELETE FROM mcp_servers WHERE user_id=$1 AND name=$2")
            .bind(user.as_ref())
            .bind(name)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(deleted > 0)
    }

    /// Reads and opens a user's sealed integration key (such as `"composio"`).
    pub(crate) async fn get_integration(
        &self,
        user: &UserKey,
        key: &CredentialKey,
        provider: &str,
    ) -> Result<Option<(SecretString, String)>> {
        let row = sqlx::query(
            "SELECT secret, last4 FROM user_integrations WHERE user_id=$1 AND provider=$2",
        )
        .bind(user.as_ref())
        .bind(provider)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let sealed: Vec<u8> = row.try_get(0)?;
        let last4: String = row.try_get(1)?;
        let owner = IntegrationOwner {
            user: user.as_ref(),
            provider,
        };
        let secret = key.open_integration(&owner, &sealed)?;
        Ok(Some((secret, last4)))
    }

    /// Reads the masked tail (`last4`) of a user's integration key without opening it.
    pub(crate) async fn get_integration_last4(
        &self,
        user: &UserKey,
        provider: &str,
    ) -> Result<Option<String>> {
        let last4: Option<String> = sqlx::query_scalar(
            "SELECT last4 FROM user_integrations WHERE user_id=$1 AND provider=$2",
        )
        .bind(user.as_ref())
        .bind(provider)
        .fetch_optional(&self.pool)
        .await?;
        Ok(last4)
    }

    /// Seals and saves (or replaces) a user's integration key.
    pub(crate) async fn save_integration(
        &self,
        user: &UserKey,
        key: &CredentialKey,
        provider: &str,
        secret: &SecretString,
        last4: &str,
    ) -> Result<()> {
        let owner = IntegrationOwner {
            user: user.as_ref(),
            provider,
        };
        let sealed = key.seal_integration(&owner, secret)?;
        sqlx::query(
            "INSERT INTO user_integrations (user_id, provider, secret, last4)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (user_id, provider) DO UPDATE
             SET secret=excluded.secret, last4=excluded.last4, updated_at=NOW()",
        )
        .bind(user.as_ref())
        .bind(provider)
        .bind(sealed)
        .bind(last4)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Deletes a user's saved integration key; returns whether a row was removed.
    pub(crate) async fn delete_integration(&self, user: &UserKey, provider: &str) -> Result<bool> {
        let deleted = sqlx::query("DELETE FROM user_integrations WHERE user_id=$1 AND provider=$2")
            .bind(user.as_ref())
            .bind(provider)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(deleted > 0)
    }
}

/// Reseals `source`'s `user_integrations` rows so `target` can open them after merge.
pub(super) async fn reseal_integrations_for(
    tx: &mut PgConnection,
    key: &CredentialKey,
    source: &str,
    target: &str,
) -> Result<()> {
    let rows = sqlx::query("SELECT provider, secret FROM user_integrations WHERE user_id=$1")
        .bind(source)
        .fetch_all(&mut *tx)
        .await?;

    for row in rows {
        let provider: String = row.try_get(0)?;
        let sealed: Vec<u8> = row.try_get(1)?;
        let from = IntegrationOwner {
            user: source,
            provider: &provider,
        };
        let Ok(plain) = key.open_integration(&from, &sealed) else {
            continue;
        };
        let to = IntegrationOwner {
            user: target,
            provider: &provider,
        };
        let resealed = key.seal_integration(&to, &plain)?;
        sqlx::query("UPDATE user_integrations SET secret=$1 WHERE user_id=$2 AND provider=$3")
            .bind(resealed)
            .bind(source)
            .bind(&provider)
            .execute(&mut *tx)
            .await?;
    }

    Ok(())
}
