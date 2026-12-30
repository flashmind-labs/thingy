//! The user's MCP servers. The registry is built on first use.

mod cloudflare;
mod custom;
mod fastmail;
mod telegram;

use super::User;
use crate::{
    app::{Reach, UserNotice},
    apps::{
        cloudflare as cloudflare_app,
        custom_mcp::{
            self, CustomProvider, Direct, Ways, config_of, custom_tools, enabled_names, info,
            is_custom, offered, ready,
        },
        mcp::{
            CLOUDFLARE, FASTMAIL, FastmailAccount, app_tools, display_name, is_fastmail,
            lost_login, preset, register_client,
        },
        permissions::ServerHints,
        shelf::Group,
        telegram::{
            TELEGRAM, accounts_from_rows as telegram_rows, cached_config as telegram_cached_config,
            telegram_tools,
        },
    },
    protocol::{McpServer, Notice},
    store::McpServerRow,
};
use anyhow::{Context, Result, bail};
use flashmind::{
    tools::mcp::{McpRegistry, McpToolCallResult},
    types::Tool,
};
use reqwest::Url;
use serde_json::Value;
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

/// How long a sign-in may take before its `state` is forgotten.
const FLOW_TTL: Duration = Duration::from_secs(10 * 60);

/// The MCP tools of a user's connected and added servers.
#[derive(Default)]
pub struct ServerTools {
    pub tools: Vec<Arc<dyn Tool>>,
    /// What the added servers say of their own tools.
    pub(crate) said: ServerHints,
    /// Fastmail and the added servers: an added server's tools load on demand, and each
    /// carries what its author says about using it.
    pub(crate) groups: Vec<Group>,
}

/// A sign-in to an added server under way.
pub(crate) struct Flow {
    server: String,
    started: Instant,
}

impl User {
    /// The saved credentials of the server `name`.
    pub(crate) async fn mcp_credentials(&self, name: &str) -> Result<Option<Value>> {
        Ok(self
            .mcp_servers()
            .await?
            .into_iter()
            .find(|row| row.name == name)
            .and_then(|row| row.credentials))
    }

    /// Forgets a server whose login was rejected and tells the user to connect it again.
    pub(crate) async fn drop_lost_mcp_login(&self, name: &str) {
        if is_custom(name) {
            self.drop_lost_custom_login(name).await;
            return;
        }

        // What it published goes on without it, so Settings asks only when it is needed.
        if name == CLOUDFLARE {
            log::info!("mcp: the Cloudflare sign-in ended; user={self}");

            if let Err(error) = self.remove_mcp(name).await {
                log::warn!("mcp: unable to forget the Cloudflare sign-in: {error:#}");
            }

            return;
        }

        let address = self
            .fastmail_accounts()
            .await
            .ok()
            .and_then(|accounts| accounts.into_iter().find(|account| account.name == name))
            .and_then(|account| account.address);
        match self.remove_mcp(name).await {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                log::warn!("mcp: unable to forget a lost login; server={name} error={error:#}");
                return;
            }
        }

        let app = display_name(name);
        let which = match &address {
            Some(address) => format!("{app} ({address})"),
            None => app.to_owned(),
        };
        log::warn!("mcp: {name} rejected the saved login, asking to reconnect; user={self}");
        let notice = UserNotice {
            user: self.id().to_owned(),
            notice: Notice {
                title: format!("Reconnect {app}"),
                body: format!("Thingy lost access to {which}. Tap to connect it again."),
                session_id: String::new(),
                // The app's slug, which the phone connects again.
                app: Some(if is_fastmail(name) { FASTMAIL } else { name }.to_owned()),
                approval: None,
                changed: false,
                group: false,
                waiting: false,
            },
            desktop: None,
            to: Reach::Everyone,
        };
        // Nobody listening just means the phone is offline; Apps still shows it.
        let _ = self.notifications.send(notice);
    }

    /// Starts a sign-in to the known server `name` and returns its URL.
    async fn start_preset_auth(&self, name: String, redirect_uri: &str) -> Result<String> {
        let mut config = self.mcp.preset(&name).context("unknown MCP server")?;
        let registry = self.mcp_registry().await;
        let started = async {
            let url = config.url.as_deref().context("the preset has no URL")?;
            config.client_id = Some(register_client(url, redirect_uri, &config.scopes).await?);
            registry.add(config).await?;
            registry.start_auth(&name, redirect_uri).await
        };
        let auth_url = self.mcp.bounded(&registry, &name, started).await?;

        if let Some(state) = state_of(&auth_url)
            && let Ok(mut flows) = self.mcp_flows.lock()
        {
            flows.retain(|_, flow| flow.started.elapsed() < FLOW_TTL && flow.server != name);
            flows.insert(
                state,
                Flow {
                    server: name,
                    started: Instant::now(),
                },
            );
        }

        Ok(auth_url)
    }

    pub(super) async fn mcp_registry(&self) -> Arc<McpRegistry> {
        self.mcp.get(&self.me).await
    }

    /// The registry of servers the user added by URL, filled as calls need them.
    async fn custom_registry(&self) -> &McpRegistry {
        self.custom_mcp
            .get_or_init(|| async {
                let provider = Arc::new(CustomProvider {
                    user: self.me.clone(),
                });
                McpRegistry::new(provider, None)
            })
            .await
    }

    /// Slugs of the catalog apps the user has credentials for, not servers they added.
    pub async fn mcp_connected(&self) -> Result<HashSet<String>> {
        let rows = self.mcp_servers().await?;
        let mut slugs: HashSet<String> = rows
            .iter()
            .filter(|row| row.credentials.is_some() && preset(&row.name).is_some())
            .filter(|row| row.name != CLOUDFLARE)
            .map(|row| {
                if is_fastmail(&row.name) {
                    FASTMAIL.to_owned()
                } else {
                    row.name.clone()
                }
            })
            .collect();

        if !telegram_rows(&rows).is_empty() {
            slugs.insert(TELEGRAM.to_owned());
        }

        Ok(slugs)
    }

    /// Catalog servers with credentials, one per Fastmail account.
    async fn connected_servers(&self) -> Result<Vec<String>> {
        Ok(self
            .mcp_servers()
            .await?
            .into_iter()
            .filter(|row| row.credentials.is_some() && preset(&row.name).is_some())
            .map(|row| row.name)
            .collect())
    }

    /// Agent tools for the user's connected servers, one per remote tool.
    pub async fn mcp_tools(&self) -> ServerTools {
        self.mcp_tools_for(None, None).await
    }

    /// Agent tools for the user's connected servers, optionally restricted by allowed app slugs
    /// (for preset servers such as Fastmail) and custom MCP server ids (`row.name`).
    pub async fn mcp_tools_for(
        &self,
        allowed_apps: Option<&HashSet<String>>,
        allowed_mcps: Option<&HashSet<String>>,
    ) -> ServerTools {
        let rows = match self.mcp_servers().await {
            Ok(rows) => rows,
            Err(error) => {
                log::warn!("mcp: unable to list servers: {error:#}");
                Vec::new()
            }
        };
        let local_servers: Vec<_> = self
            .desktops
            .local_mcp_of(self.id())
            .into_iter()
            .filter(|(_, server)| allowed_mcps.is_none_or(|set| set.contains(server.id.as_str())))
            .collect();
        if rows.is_empty() && local_servers.is_empty() {
            return ServerTools::default();
        }
        let allow_fastmail = allowed_apps.is_none_or(|set| set.contains(FASTMAIL));
        let accounts = if allow_fastmail {
            fastmail_rows(&rows)
        } else {
            Vec::new()
        };
        let mut tools = Vec::new();
        let mut said = ServerHints::new();
        let mut groups = Vec::new();

        if !accounts.is_empty() {
            if accounts.len() > 1 {
                // The agent picks accounts by address, so learn missing ones for the next run.
                self.learn_addresses_later(&accounts);
            }

            let registry = self.mcp_registry().await;
            tools = app_tools(&self.mcp, &registry, &accounts);
            // Every account is the same server, so the first one's instructions stand for all.
            let said = rows
                .iter()
                .find(|row| accounts.first().is_some_and(|first| first.name == row.name))
                .and_then(|row| offered(row).instructions);
            groups.push(Group::fastmail().said(said.as_deref()));
        }

        let allow_telegram = allowed_apps.is_none_or(|set| set.contains(TELEGRAM));

        if allow_telegram {
            let tg_accounts = telegram_rows(&rows);

            if !tg_accounts.is_empty()
                && let Some(config) = telegram_cached_config(&rows)
            {
                let (tg_tools, tg_hints) =
                    telegram_tools(&self.direct_mcp, &tg_accounts, &config.cached_tools);
                tools.extend(tg_tools);
                said.extend(tg_hints);
                groups.push(Group::telegram().said(config.instructions.as_deref()));
            }
        }

        if allowed_mcps.is_none_or(|set| set.contains(cloudflare_app::ASSISTANT))
            && let Some(row) = rows
                .iter()
                .find(|row| row.name == CLOUDFLARE && row.credentials.is_some())
        {
            match self.store.cloudflare_assistant().await {
                Ok(true) => {
                    let offered = offered(row);
                    let (added, hints) = cloudflare_app::assistant_tools(&self.me, &offered);
                    tools.extend(added);
                    said.extend(hints);
                    groups.push(cloudflare_app::group(&offered));
                }
                Ok(false) => {}
                Err(error) => log::warn!("mcp: unable to read the Cloudflare switch: {error:#}"),
            }
        }

        let custom_rows: Vec<_> = rows
            .into_iter()
            .filter(|row| {
                ready(row) && allowed_mcps.is_none_or(|set| set.contains(row.name.as_str()))
            })
            .collect();

        if !custom_rows.is_empty() {
            let registry = self.custom_registry().await;
            let reach = Ways {
                registry: registry.clone(),
                direct: self.direct_mcp.clone(),
                desktops: self.desktops.clone(),
                networks: self.networks.clone(),
            };
            let (custom, hints) = custom_tools(&reach, &self.me, self.id(), &custom_rows);
            tools.extend(custom);
            said.extend(hints);
            groups.extend(custom_rows.iter().filter_map(|row| {
                let group = Group::custom(&row.name, &row.custom.as_ref()?.label);
                Some(group.said(offered(row).instructions.as_deref()))
            }));
        }

        if !local_servers.is_empty() {
            let (local_tools, local_hints, local_groups) =
                custom_mcp::local_desktop_tools(&self.desktops, self.id(), &local_servers);
            tools.extend(local_tools);
            said.extend(local_hints);
            groups.extend(local_groups);
        }

        ServerTools {
            tools,
            said,
            groups,
        }
    }

    /// Calls one tool outside any run; JSON text in the result is parsed.
    pub async fn call_mcp(&self, server: &str, tool: &str, arguments: Value) -> Result<Value> {
        let result = self.call_mcp_content(server, tool, arguments).await?;
        let text: String = result
            .content
            .iter()
            .filter_map(|content| content.as_text())
            .collect();
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    /// Calls one tool outside any run, keeping any files it returns.
    pub(crate) async fn call_mcp_content(
        &self,
        server: &str,
        tool: &str,
        arguments: Value,
    ) -> Result<McpToolCallResult> {
        let result = self.call_mcp_server(server, tool, arguments).await?;

        if result.is_error {
            // Error text says what went wrong; it is clipped in case it echoes content.
            let reason: String = result
                .content
                .iter()
                .filter_map(|content| content.as_text())
                .flat_map(str::chars)
                .take(200)
                .collect();
            bail!("{server} {tool} returned an error: {reason}");
        }

        Ok(result)
    }

    /// Calls one tool, forgetting a login the server rejected. An error the tool answers is a result.
    async fn call_mcp_server(
        &self,
        server: &str,
        tool: &str,
        arguments: Value,
    ) -> Result<McpToolCallResult> {
        let registry = self.mcp_registry().await;
        let result = self.mcp.call(&registry, server, tool, arguments).await;

        if let Err(error) = &result
            && lost_login(error)
        {
            self.drop_lost_mcp_login(server).await;
        }

        result
    }

    /// Disconnects and forgets the server and its tokens; whether it was connected.
    pub async fn remove_mcp(&self, name: &str) -> Result<bool> {
        let existed = self
            .connected_servers()
            .await?
            .iter()
            .any(|server| server == name);
        let registry = self.mcp_registry().await;
        let mut forgotten = false;

        if registry.get_config(name).await.is_some() {
            // Closing can wait on a stuck call; the row goes either way.
            match self
                .mcp
                .bounded(&registry, name, registry.remove(name))
                .await
            {
                Ok(()) => forgotten = true,
                Err(error) => {
                    log::warn!("mcp: unable to close {name}, forgetting it anyway: {error:#}");
                }
            }
        }

        if !forgotten {
            self.delete_mcp_server(name).await?;
        }

        Ok(existed)
    }

    /// Reconnects every connected server once, which refreshes and saves expired tokens.
    pub(crate) async fn keep_mcp_alive(&self) {
        let connected = match self.connected_servers().await {
            Ok(connected) if !connected.is_empty() => connected,
            Ok(_) => return,
            Err(error) => {
                log::warn!("mcp: keep-alive unable to list servers: {error:#}");
                return;
            }
        };

        for name in connected {
            // Asked again each time: one that runs out of time is replaced.
            let registry = self.mcp_registry().await;
            let reconnected = self
                .mcp
                .bounded(&registry, &name, registry.reconnect(&name))
                .await;

            if let Err(error) = reconnected {
                log::warn!("mcp: keep-alive reconnect failed; server={name} error={error:#}");

                if lost_login(&error) {
                    self.drop_lost_mcp_login(&name).await;
                }
            }
        }
    }
}

/// The Fastmail accounts among `rows` that finished signing in, oldest first.
fn fastmail_rows(rows: &[McpServerRow]) -> Vec<FastmailAccount> {
    rows.iter()
        .filter(|row| row.credentials.is_some() && is_fastmail(&row.name))
        .map(|row| FastmailAccount {
            name: row.name.clone(),
            address: row.address.clone().filter(|address| !address.is_empty()),
        })
        .collect()
}

/// The `state` an authorization URL carries.
fn state_of(auth_url: &str) -> Option<String> {
    Url::parse(auth_url)
        .ok()?
        .query_pairs()
        .find_map(|(key, value)| (key == "state").then(|| value.into_owned()))
}

/// What the app lists for an added server's row.
fn server_info(row: &McpServerRow, direct: &Direct) -> Option<McpServer> {
    let custom = row.custom.as_ref()?;
    let defs = config_of(row, custom).cached_tools;
    let tools = enabled_names(&row.name, &defs, &custom.tools_off);
    Some(info(
        &row.name,
        custom,
        ready(row),
        tools,
        Some(direct.process(&row.name)),
    ))
}

/// Why a custom server that offers no usable sign-in was not added.
fn no_sign_in(label: &str) -> String {
    format!(
        "{label} asks for a sign-in but offers no browser one Thingy can use. It may take a \
         token or an API key instead, or the URL is wrong."
    )
}
