//! A user's Telegram accounts: multi-account login, removal and tool discovery.

use super::super::User;
use crate::{
    apps::{
        internal,
        permissions::ServerTool,
        telegram::{
            self, CodeOutcome, TelegramAccount, accounts_from_rows, cli_auth_code, cli_auth_logout,
            cli_auth_password, cli_auth_start, format_label, is_telegram, store_dir, target,
            telegram_name, telegram_offset,
        },
    },
    protocol::{ApiError, AppAccount, SecretText, TelegramAuthStep},
};
use anyhow::Result;
use flashmind::tools::mcp::McpServerConfig;
use serde_json::json;
use std::path::Path;

impl User {
    /// Connected Telegram accounts, oldest (the default) first.
    pub(crate) async fn telegram_accounts(&self) -> Result<Vec<TelegramAccount>> {
        Ok(accounts_from_rows(&self.mcp_servers().await?))
    }

    /// Whether Telegram can run for the user. Its accounts live in folders of the server's
    /// workspace that are not split by person, so members get none.
    pub(crate) fn has_telegram(&self) -> bool {
        telegram::available() && !self.is_member()
    }

    /// Cached Telegram tools for Settings > Apps permissions.
    pub(crate) async fn telegram_server_tools(&self) -> Result<Vec<ServerTool>> {
        Ok(telegram::server_tools(&self.mcp_servers().await?))
    }

    /// Step 1 of Telegram sign-in: allocates an account slot (`/data/workspace/telegramX`)
    /// and asks Telegram to send a login code to `phone`.
    pub async fn start_telegram_auth(
        &self,
        phone: &str,
        add: bool,
    ) -> Result<TelegramAuthStep, ApiError> {
        if !self.has_telegram() {
            return Err(ApiError::bad_request(
                "This Thingy server cannot run Telegram for you.",
            ));
        }

        let phone = phone.trim();

        if phone.is_empty() {
            return Err(ApiError::bad_request(
                "Enter your phone number in international format, e.g. +15550001111.",
            ));
        }

        let accounts = self
            .telegram_accounts()
            .await
            .map_err(internal("list Telegram accounts"))?;
        let offset = if add || accounts.is_empty() {
            (1usize..)
                .find(|&n| !accounts.iter().any(|a| a.offset == n))
                .ok_or(ApiError::Internal {})?
        } else {
            accounts[0].offset
        };
        let account_id = telegram_name(offset);
        let dir = store_dir(offset);

        // If reusing a half-finished slot, ensure no stale MCP child holds its DB.
        self.direct_mcp.close(&account_id).await;

        telegram::ensure_installed().await.map_err(|error| {
            ApiError::bad_request(format!("Could not install Telegram support: {error}"))
        })?;

        cli_auth_start(&dir, phone)
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;

        // Remember the phone in the pending row's label until login finishes (credentials stay NULL).
        self.save_mcp_config(&account_id, json!({ "name": account_id }))
            .await
            .map_err(internal("save Telegram pending row"))?;
        let _ = self
            .store
            .set_mcp_address(&self.key, &account_id, Some(phone))
            .await;

        Ok(TelegramAuthStep::Code {
            account_id,
            phone: phone.to_owned(),
        })
    }

    /// Step 2 of Telegram sign-in: submits the login code for `account_id`.
    pub async fn submit_telegram_code(
        &self,
        account_id: &str,
        code: &str,
    ) -> Result<TelegramAuthStep, ApiError> {
        let offset = telegram_offset(account_id).ok_or(ApiError::NotFound {})?;
        let code = code.trim();

        if code.is_empty() {
            return Err(ApiError::bad_request(
                "Enter the login code Telegram sent you.",
            ));
        }

        let dir = store_dir(offset);
        let outcome = cli_auth_code(&dir, code)
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;

        match outcome {
            CodeOutcome::PasswordRequired { hint } => Ok(TelegramAuthStep::Password {
                account_id: account_id.to_owned(),
                hint,
            }),
            CodeOutcome::LoggedIn { user } => {
                let account = self
                    .finish_telegram_login(account_id, offset, &dir, user.as_deref())
                    .await?;
                Ok(TelegramAuthStep::Connected { account })
            }
        }
    }

    /// Step 3 of Telegram sign-in: submits the 2FA password for `account_id`.
    pub async fn submit_telegram_password(
        &self,
        account_id: &str,
        password: SecretText,
    ) -> Result<TelegramAuthStep, ApiError> {
        let offset = telegram_offset(account_id).ok_or(ApiError::NotFound {})?;
        let raw = password.expose();

        if raw.is_empty() {
            return Err(ApiError::bad_request("Enter your two-factor password."));
        }

        let dir = store_dir(offset);
        let user = cli_auth_password(&dir, raw)
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        let account = self
            .finish_telegram_login(account_id, offset, &dir, user.as_deref())
            .await?;
        Ok(TelegramAuthStep::Connected { account })
    }

    /// Connects `tgcli-mcp --store <dir> --human`, caches its tools and instructions,
    /// and marks the account row as connected.
    async fn finish_telegram_login(
        &self,
        account_id: &str,
        offset: usize,
        dir: &Path,
        user: Option<&str>,
    ) -> Result<AppAccount, ApiError> {
        let phone = self.mcp_servers().await.ok().and_then(|rows| {
            rows.into_iter()
                .find(|row| row.name == account_id)
                .and_then(|row| row.address)
        });
        let label = format_label(user, phone.as_deref());
        telegram::ensure_installed().await.map_err(|error| {
            ApiError::bad_request(format!("Could not install Telegram support: {error}"))
        })?;
        self.connect_telegram(account_id, dir)
            .await
            .map_err(|error| {
                log::warn!("telegram: tgcli-mcp connect failed for {account_id}: {error:#}");
                ApiError::bad_request(format!(
                    "Signed in to Telegram, but tgcli-mcp could not start: {error}"
                ))
            })?;
        self.save_mcp_credentials(
            account_id,
            json!({
                "offset": offset,
                "store": dir.to_string_lossy(),
            }),
        )
        .await
        .map_err(internal("save Telegram credentials"))?;
        self.store
            .set_mcp_address(&self.key, account_id, label.as_deref())
            .await
            .map_err(internal("save Telegram account label"))?;
        self.queue_profile_scan(&[crate::apps::telegram::TELEGRAM.to_owned()]);

        Ok(AppAccount {
            id: account_id.to_owned(),
            address: label,
        })
    }

    /// Starts `tgcli-mcp` for the account again and saves the tools it offers.
    async fn connect_telegram(&self, account_id: &str, dir: &Path) -> Result<()> {
        let offered = self
            .direct_mcp
            .connect(account_id, &target(dir), None)
            .await?;
        let config = McpServerConfig {
            name: account_id.to_owned(),
            cached_tools: offered.tools,
            instructions: offered.instructions,
            ..Default::default()
        };
        self.save_mcp_config(account_id, serde_json::to_value(&config)?)
            .await
    }

    /// Installs a newer `tgcli` release when there is one and starts every account on it,
    /// or goes back to the one before if an account does not start. Returns the new version.
    pub(crate) async fn update_telegram(&self) -> Result<Option<String>> {
        if !self.has_telegram() {
            return Ok(None);
        }

        let accounts = self.telegram_accounts().await?;

        if accounts.is_empty() {
            return Ok(None);
        }

        let Some(update) = telegram::update().await? else {
            return Ok(None);
        };

        for account in &accounts {
            let Err(error) = self
                .connect_telegram(&account.name, &account.store_dir)
                .await
            else {
                continue;
            };

            let version = update.version.clone();
            update.undo()?;

            for account in &accounts {
                self.direct_mcp.close(&account.name).await;
            }

            return Err(error.context(format!(
                "tgcli {version} did not start, so the version before it stays"
            )));
        }

        let version = update.version.clone();
        update.keep();
        log::info!("telegram: updated tgcli; version={version}");
        Ok(Some(version))
    }

    /// Updates Telegram when a newer version is out, and starts the account `id` again.
    /// Returns the version it updated to.
    pub(crate) async fn restart_telegram(&self, id: &str) -> Result<Option<String>, ApiError> {
        let accounts = self
            .telegram_accounts()
            .await
            .map_err(internal("list Telegram accounts"))?;
        let account = accounts
            .iter()
            .find(|account| account.name == id)
            .ok_or(ApiError::NotFound {})?;
        let updated = self
            .update_telegram()
            .await
            .map_err(|error| ApiError::bad_request(format!("{error:#}")))?;

        if updated.is_none() {
            self.connect_telegram(&account.name, &account.store_dir)
                .await
                .map_err(|error| ApiError::bad_request(format!("{error:#}")))?;
        }

        Ok(updated)
    }

    /// Disconnects and removes one Telegram account by id (`telegram-1`, ...).
    pub async fn remove_telegram_account(&self, id: &str) -> Result<(), ApiError> {
        if !is_telegram(id) {
            return Err(ApiError::NotFound {});
        }

        let accounts = self
            .telegram_accounts()
            .await
            .map_err(internal("list Telegram accounts"))?;
        let Some(account) = accounts.into_iter().find(|a| a.name == id) else {
            return Err(ApiError::NotFound {});
        };

        self.direct_mcp.close(id).await;
        cli_auth_logout(&account.store_dir).await;
        self.delete_mcp_server(id)
            .await
            .map_err(internal("delete Telegram account"))?;
        Ok(())
    }

    /// Disconnects every Telegram account. Returns whether there was at least one.
    pub async fn remove_telegram(&self) -> Result<bool> {
        let accounts = self.telegram_accounts().await?;

        if accounts.is_empty() {
            return Ok(false);
        }

        for account in accounts {
            self.direct_mcp.close(&account.name).await;
            cli_auth_logout(&account.store_dir).await;
            self.delete_mcp_server(&account.name).await?;
        }

        // Also clean up any half-finished pending rows.
        for row in self.mcp_servers().await? {
            if is_telegram(&row.name) && row.custom.is_none() {
                self.direct_mcp.close(&row.name).await;
                self.delete_mcp_server(&row.name).await?;
            }
        }

        Ok(true)
    }
}
