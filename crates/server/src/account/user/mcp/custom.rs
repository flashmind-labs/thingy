//! A user's custom MCP servers: adding, signing in, their tools.

use super::{super::User, FLOW_TTL, Flow, no_sign_in, server_info, state_of};
use crate::{
    app::{Reach, UserNotice},
    apps::{
        cloudflare::ASSISTANT,
        custom_mcp::transport::Computer,
        custom_mcp::{
            self, Auth, LIMITS, MAX_LABEL, MAX_URL, Offered, Outcome, SavedProxy, Target,
            Transport, check_url, choose, config_of, enabled_names, host_of, hosted::Hosted, icon,
            info, is_custom, is_http, ready, recheck, refused, register, server_name, server_tools,
            tool_list,
        },
        internal,
        mcp::{check_redirect, lost_login},
        permissions::ServerTool,
        rayfish,
    },
    protocol::{
        ApiError, DeviceKind, MCP_APP_CALLBACK, McpAuth, McpConnect, McpPlace, McpServer, McpTools,
        McpTransport, Notice, SecretText,
    },
    store::{CustomMcp, McpServerRow},
    tools::fetch::leads_to_public,
    vault::SecretName,
};
use anyhow::Result;
use flashmind::tools::mcp::McpServerConfig;
use iroh::EndpointId;
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use std::time::Instant;

impl User {
    /// The servers the user added by URL.
    pub async fn list_custom_mcp(&self) -> Result<Vec<McpServer>, ApiError> {
        let rows = self
            .mcp_servers()
            .await
            .map_err(internal("list MCP servers"))?;
        self.find_missing_icons(&rows);
        Ok(rows
            .iter()
            .filter_map(|row| server_info(row, &self.direct_mcp))
            .collect())
    }

    /// Looks for the site icons of servers that have none yet, in the background, so a later
    /// list shows them.
    fn find_missing_icons(&self, rows: &[McpServerRow]) {
        let missing = rows.iter().filter_map(|row| {
            let custom = row.custom.as_ref().filter(|custom| is_http(custom))?;
            (!custom.transport.proxied(&row.name)
                && custom.icon_url.is_none()
                && icon::due(&custom.url))
            .then(|| (row.name.clone(), custom.url.clone()))
        });

        for (name, url) in missing {
            let store = self.store.clone();
            let key = self.key.clone();
            tokio::spawn(async move {
                let Some(found) = icon::find(&url).await else {
                    return;
                };

                if let Err(error) = store.set_found_mcp_icon(&key, &name, &url, &found).await {
                    log::warn!("mcp: unable to save an icon; server={name} error={error:#}");
                }
            });
        }
    }

    /// Adds a server by URL and connects it, with `token` as its bearer token when given,
    /// or starts its sign-in back to `redirect_uri` (see `sign_in_redirect`).
    pub async fn add_custom_mcp(
        &self,
        label: &str,
        url: &str,
        token: Option<SecretString>,
        redirect_uri: Option<&str>,
    ) -> Result<McpConnect, ApiError> {
        let token = token.filter(|token| !token.expose_secret().trim().is_empty());
        let auth = match token {
            Some(token) => McpAuth::Bearer {
                token: SecretText::new(token.expose_secret()),
            },
            None => McpAuth::None,
        };
        let transport = McpTransport::Http {
            url: url.to_owned(),
            auth,
        };
        self.add_custom_mcp_with(label, transport, redirect_uri)
            .await
    }

    /// Adds a server reached over `transport` and connects it, or starts its sign-in back to
    /// `redirect_uri` (see `sign_in_redirect`).
    pub async fn add_custom_mcp_with(
        &self,
        label: &str,
        transport: McpTransport,
        redirect_uri: Option<&str>,
    ) -> Result<McpConnect, ApiError> {
        let redirect_uri = sign_in_redirect(redirect_uri)?;
        self.add_mcp(label, transport, Some(&redirect_uri)).await
    }

    /// Adds a server as `add_custom_mcp_with` does. It guesses how the server signs in when
    /// `transport` does not say. With no `redirect_uri` a sign-in is not started: the server
    /// comes back with `sign_in` set, and connected when some of it works without one.
    pub(crate) async fn add_mcp(
        &self,
        label: &str,
        transport: McpTransport,
        redirect_uri: Option<&str>,
    ) -> Result<McpConnect, ApiError> {
        let label = label.trim();
        let (transport, given) = self.checked_transport(transport).await?;

        if label.is_empty() || label.chars().count() > MAX_LABEL || given.len() > MAX_URL {
            return Err(ApiError::bad_request(
                "Give the server a short name and its URL or command.",
            ));
        }

        let name = server_name(label)
            .ok_or_else(|| ApiError::bad_request("The name needs at least one letter or digit."))?;
        let url = match &transport {
            Transport::Http { .. } => check_url(&given)
                .await
                .map_err(|error| ApiError::bad_request(error.to_string()))?
                .to_string(),
            // Only `deploy_mcp` makes one of these.
            Transport::Hosted(_) => given,
            Transport::Stdio(stdio) => {
                self.check_secrets(&stdio.secrets).await?;

                if stdio.place == McpPlace::Server && !custom_mcp::direct::runs_commands() {
                    return Err(ApiError::bad_request(
                        "This Thingy server cannot run commands. Run the server on the Mac.",
                    ));
                }

                given
            }
        };
        check_reach(&transport, &url)?;
        self.check_member_reach(&transport, &name, &url).await?;
        let rows = self
            .mcp_servers()
            .await
            .map_err(internal("list MCP servers"))?;
        if rows.iter().any(|row| row.name == name) {
            return Err(ApiError::bad_request(format!(
                "You already have a server called {label}."
            )));
        }

        if transport.proxy().is_some() && custom_mcp::proxy_key(&name).is_some() {
            return Err(ApiError::bad_request("The server manages this proxy."));
        }

        let custom = CustomMcp {
            url,
            label: label.to_owned(),
            sign_in: false,
            tools_off: Vec::new(),
            transport,
            icon_url: None,
        };
        let added = self
            .store
            .add_custom_mcp(&self.key, &name, &custom)
            .await
            .map_err(internal("add MCP server"))?;
        if !added {
            return Err(ApiError::bad_request("That name is taken."));
        }

        let http = is_http(&custom);
        let url = custom.url.clone();
        let mut connect = if http && !custom.transport.proxied(&name) {
            icon::due(&url);
            let (connect, found) = tokio::join!(
                self.connect_guessing(&name, custom, redirect_uri),
                icon::find(&url)
            );

            match (connect, found) {
                (Ok(mut connect), Some(found)) => {
                    if let Err(error) = self
                        .store
                        .set_found_mcp_icon(&self.key, &name, &url, &found)
                        .await
                    {
                        log::warn!("mcp: unable to save an icon; server={name} error={error:#}");
                    }

                    connect.server.icon_url = Some(found);
                    Ok(connect)
                }
                (connect, _) => connect,
            }
        } else {
            self.connect_custom(&name, custom, redirect_uri).await
        };

        if connect.is_err() {
            // Nothing was saved worth keeping: the user fixes it and adds again.
            self.direct_mcp.close(&name).await;
            let _ = self.delete_mcp_server(&name).await;
        }

        if let Ok(connect) = &mut connect {
            connect.server.process = connect
                .server
                .process
                .as_ref()
                .map(|_| self.direct_mcp.process(&name));
        }

        connect
    }

    /// Sends the added HTTP server `id` through the proxy at `value`, or directly.
    pub async fn set_custom_mcp_proxy(
        &self,
        id: &str,
        value: Option<SecretText>,
    ) -> Result<McpServer, ApiError> {
        let proxy = value
            .as_ref()
            .map(custom_mcp::transport::checked_proxy)
            .transpose()
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        self.reroute_custom_mcp(id, proxy.map(SavedProxy::Url))
            .await
    }

    /// Refuses a member's server that this machine would reach on its own ports or private
    /// network, where the admin's services are: only https at a public address, through no
    /// proxy. Https also keeps out a name that later leads to a local port, as those have no
    /// certificate for it.
    async fn check_member_reach(
        &self,
        transport: &Transport,
        name: &str,
        url: &str,
    ) -> Result<(), ApiError> {
        if !self.is_member() || !matches!(transport, Transport::Http { .. }) {
            return Ok(());
        }

        let public = match reqwest::Url::parse(url) {
            Ok(url) => url.scheme() == "https" && leads_to_public(&url).await,
            Err(_) => false,
        };

        if public && !transport.proxied(name) {
            return Ok(());
        }

        Err(ApiError::bad_request(
            "On this server you can add servers at public https:// addresses, without a proxy.",
        ))
    }

    /// The user's computers, which run their stdio servers.
    pub(crate) async fn computers(&self) -> Result<Vec<Computer>, ApiError> {
        let keys = self
            .account_keys()
            .await
            .map_err(internal("list the user's computers"))?;

        Ok(keys
            .into_iter()
            .filter(|key| key.kind == DeviceKind::Desktop {})
            .filter_map(|key| {
                Some(Computer {
                    id: key.endpoint_id.parse().ok()?,
                    name: key.name,
                })
            })
            .collect())
    }

    /// Whether the computer `id` is linked now.
    pub(crate) fn has_link(&self, id: &EndpointId) -> bool {
        self.desktops.link_of(self.id(), Some(id)).is_some()
    }

    /// `transport` checked, with the computer it runs on: the one it names, or
    /// else the Mac linked last.
    pub(crate) async fn checked_transport(
        &self,
        transport: McpTransport,
    ) -> Result<(Transport, String), ApiError> {
        let asked = match &transport {
            McpTransport::Stdio { computer, .. }
            | McpTransport::StdioWithSecrets { computer, .. } => computer.clone(),
            _ => None,
        };
        let (mut transport, given) = Transport::from_request(transport)
            .map_err(|error| ApiError::bad_request(error.to_string()))?;

        if let Transport::Stdio(stdio) = &transport
            && stdio.place == McpPlace::Server
            && self.is_member()
        {
            return Err(ApiError::bad_request(
                "Only the server's admin can run programs on it. Run this one on your Mac, or add a server by its URL.",
            ));
        }

        if let Transport::Stdio(stdio) = &mut transport
            && stdio.place == McpPlace::Mac
        {
            stdio.computer = match asked {
                Some(id) => Some(self.computer(&id).await?),
                None => match self.desktops.link_of(self.id(), None) {
                    Some(mac) => self.computer(&mac.remote_id().to_string()).await.ok(),
                    None => None,
                },
            };
        }

        Ok((transport, given))
    }

    async fn computer(&self, id: &str) -> Result<Computer, ApiError> {
        self.computers()
            .await?
            .into_iter()
            .find(|computer| computer.id.to_string() == id)
            .ok_or_else(|| ApiError::bad_request("That computer is not linked to your account."))
    }

    /// Moves the added server `id` to the user's `computer`, which stays only if it starts there.
    pub async fn set_mcp_computer(&self, id: &str, computer: &str) -> Result<McpServer, ApiError> {
        let row = self.custom_row(id).await?;
        let mut custom = row.custom.ok_or(ApiError::NotFound {})?;
        let old = custom.transport.clone();
        let computer = self.computer(computer).await?;

        match &mut custom.transport {
            Transport::Stdio(stdio) if stdio.place == McpPlace::Mac => {
                stdio.computer = Some(computer);
            }
            _ => {
                return Err(ApiError::bad_request(
                    "Only a server that runs on your computer can move to another.",
                ));
            }
        }

        self.store
            .set_mcp_transport(&self.key, id, &custom.transport, false)
            .await
            .map_err(internal("save the MCP server's computer"))?;
        self.close_custom(id).await;
        let moved = self
            .connect_custom(id, custom, Some(MCP_APP_CALLBACK))
            .await;

        if moved.is_err() {
            self.close_custom(id).await;
            self.store
                .set_mcp_transport(&self.key, id, &old, false)
                .await
                .map_err(internal("restore the MCP server's computer"))?;
        }

        moved.map(|connect| connect.server)
    }

    /// Starts the added server `id` again, one that runs a command, and reads its tools again.
    pub(crate) async fn restart_mcp(&self, id: &str) -> Result<McpServer, ApiError> {
        let row = self.custom_row(id).await?;

        if row.custom.as_ref().is_none_or(is_http) {
            return Err(ApiError::bad_request(
                "Only a server that runs a command can be started again.",
            ));
        }

        self.reconnect_custom_mcp(id, None)
            .await
            .map(|connect| connect.server)
    }

    /// Gives the added server `id` the image at `icon_url` as its icon. An icon it has stays
    /// unless it does not load or `replace` is set. Returns the server's name.
    pub(crate) async fn set_custom_mcp_icon(
        &self,
        id: &str,
        icon_url: &str,
        replace: bool,
    ) -> Result<String, ApiError> {
        let row = self.custom_row(id).await?;
        let custom = row.custom.ok_or(ApiError::NotFound {})?;

        if let Some(current) = &custom.icon_url
            && !replace
            && icon::shows(current).await
        {
            return Err(ApiError::bad_request(format!(
                "{} already has an icon that loads.",
                custom.label
            )));
        }

        let icon_url = icon::check(icon_url)
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        self.store
            .set_mcp_icon(&self.key, id, &icon_url)
            .await
            .map_err(internal("save MCP icon"))?;
        Ok(custom.label)
    }

    /// Sends the added HTTP server `id` over the user's Rayfish networks.
    pub async fn use_rayfish_for_mcp(&self, id: &str) -> Result<McpServer, ApiError> {
        self.reroute_custom_mcp(id, Some(SavedProxy::Rayfish)).await
    }

    /// Sends the added HTTP server `id` over the user's tailnet.
    pub async fn use_tailscale_for_mcp(&self, id: &str) -> Result<McpServer, ApiError> {
        self.reroute_custom_mcp(id, Some(SavedProxy::Tailscale))
            .await
    }

    /// Connects `id` again through `route`, which stays only if that works.
    async fn reroute_custom_mcp(
        &self,
        id: &str,
        route: Option<SavedProxy>,
    ) -> Result<McpServer, ApiError> {
        let row = self.custom_row(id).await?;
        let mut custom = row.custom.ok_or(ApiError::NotFound {})?;
        let old = custom.transport.clone();
        let Transport::Http { auth, proxy } = &mut custom.transport else {
            return Err(ApiError::bad_request("Only HTTP servers support proxies."));
        };

        if custom_mcp::proxy_key(id).is_some() {
            return Err(ApiError::bad_request("The server manages this proxy."));
        }

        if custom.sign_in || matches!(auth, Auth::SignIn) {
            return Err(ApiError::bad_request(
                "OAuth sign-in through an MCP proxy is unsupported.",
            ));
        }

        *proxy = route;
        check_reach(&custom.transport, &custom.url)?;
        self.check_member_reach(&custom.transport, id, &custom.url)
            .await?;
        self.store
            .set_mcp_transport(&self.key, id, &custom.transport, false)
            .await
            .map_err(internal("save MCP proxy"))?;
        self.close_custom(id).await;

        let result = self
            .connect_custom(id, custom, Some(MCP_APP_CALLBACK))
            .await
            .and_then(|connected| {
                if connected.auth_url.is_some() {
                    return Err(ApiError::bad_request(
                        "Change sign-in before removing this proxy.",
                    ));
                }
                Ok(connected.server)
            });

        if result.is_err() {
            self.close_custom(id).await;
            self.store
                .set_mcp_transport(&self.key, id, &old, false)
                .await
                .map_err(internal("restore MCP proxy"))?;
        }

        result
    }

    /// Changes how Thingy signs in to the added HTTP server `id`, forgetting its old login,
    /// then connects it again as `reconnect_custom_mcp` does.
    pub async fn set_custom_mcp_auth(
        &self,
        id: &str,
        auth: McpAuth,
        redirect_uri: Option<&str>,
    ) -> Result<McpConnect, ApiError> {
        let redirect_uri = sign_in_redirect(redirect_uri)?;
        let row = self.custom_row(id).await?;
        let mut custom = row.custom.clone().ok_or(ApiError::NotFound {})?;

        if !is_http(&custom) {
            return Err(ApiError::bad_request(
                "Only a server reached by URL signs in. Remove this one and add it again to \
                 change its command or environment.",
            ));
        }

        let auth =
            Auth::try_from(auth).map_err(|error| ApiError::bad_request(error.to_string()))?;
        let (old, old_sign_in) = (custom.transport.clone(), custom.sign_in);
        let signs_in = matches!(auth, Auth::None | Auth::SignIn);
        custom.transport = Transport::Http {
            auth,
            proxy: old.proxy().cloned(),
        };
        custom.sign_in = false;
        self.store
            .set_mcp_transport(&self.key, id, &custom.transport, false)
            .await
            .map_err(internal("save MCP sign-in"))?;
        self.close_custom(id).await;
        let connect = self.connect_custom(id, custom, Some(&redirect_uri)).await;

        match &connect {
            // A method with its own credentials leaves no use for an old OAuth login.
            Ok(_) if !signs_in && row.credentials.is_some() => {
                let _ = self.save_mcp_credentials(id, Value::Null).await;
            }
            Ok(_) => {}
            // The new sign-in failed: the old one stays, login and all.
            Err(_) => {
                if let Err(error) = self
                    .store
                    .set_mcp_transport(&self.key, id, &old, old_sign_in)
                    .await
                {
                    log::warn!("mcp: unable to restore a sign-in; server={id} error={error:#}");
                }

                self.close_custom(id).await;
            }
        }

        connect
    }

    /// Renames the added server `id`. Its id and tool names stay, so its permissions, chats and
    /// connection carry on as they were.
    pub async fn rename_custom_mcp(&self, id: &str, label: &str) -> Result<McpServer, ApiError> {
        let label = label.trim();

        if label.is_empty() || label.chars().count() > MAX_LABEL {
            return Err(ApiError::bad_request(format!(
                "Give the server a name of 1 to {MAX_LABEL} characters."
            )));
        }

        if !label.chars().any(char::is_alphanumeric) {
            return Err(ApiError::bad_request(
                "The name needs at least one letter or digit.",
            ));
        }

        let rows = self
            .mcp_servers()
            .await
            .map_err(internal("list MCP servers"))?;
        let taken = rows.iter().any(|other| {
            other.name != id
                && other
                    .custom
                    .as_ref()
                    .is_some_and(|custom| custom.label.trim().eq_ignore_ascii_case(label))
        });
        let Some(mut row) = rows
            .into_iter()
            .find(|row| is_custom(id) && row.name == id && row.custom.is_some())
        else {
            return Err(ApiError::NotFound {});
        };

        if taken {
            return Err(ApiError::bad_request(format!(
                "You already have a server called {label}."
            )));
        }

        let renamed = self
            .store
            .set_mcp_label(&self.key, id, label)
            .await
            .map_err(internal("rename MCP server"))?;

        if !renamed {
            return Err(ApiError::NotFound {});
        }

        if let Some(custom) = row.custom.as_mut() {
            custom.label = label.to_owned();
        }

        server_info(&row, &self.direct_mcp).ok_or(ApiError::NotFound {})
    }

    /// Closes the connection to an added server, wherever it is.
    async fn close_custom(&self, id: &str) {
        if let Some(registry) = self.custom_mcp.get() {
            let _ = registry.remove(id).await;
        }

        self.direct_mcp.close(id).await;
    }

    /// Saves the tools and instructions an added server offered, as the registry does for its
    /// servers.
    pub(crate) async fn save_custom_tools(&self, name: &str, offered: &Offered) {
        let kept = McpServerConfig {
            name: name.to_owned(),
            cached_tools: offered.tools.clone(),
            instructions: offered.instructions.clone(),
            ..Default::default()
        };
        let saved = match serde_json::to_value(&kept) {
            Ok(config) => self.save_mcp_config(name, config).await,
            Err(error) => Err(error.into()),
        };

        if let Err(error) = saved {
            log::warn!("mcp: unable to save tools; server={name} error={error:#}");
        }
    }

    /// The server `label` added before with the same URL that waits for a sign-in, or that
    /// `transport` now asks to sign in to, so adding it again goes on with that one.
    pub(crate) async fn unfinished_mcp(
        &self,
        label: &str,
        transport: &McpTransport,
    ) -> Result<Option<McpServer>, ApiError> {
        let McpTransport::Http {
            url,
            auth: auth @ (McpAuth::None | McpAuth::OAuth),
        } = transport
        else {
            return Ok(None);
        };
        let Some(name) = server_name(label.trim()) else {
            return Ok(None);
        };
        let url = check_url(url)
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?
            .to_string();
        let rows = self
            .mcp_servers()
            .await
            .map_err(internal("list MCP servers"))?;

        Ok(rows
            .into_iter()
            .find(|row| {
                row.name == name
                    && row.credentials.is_none()
                    && row.custom.as_ref().is_some_and(|custom| custom.url == url)
                    && (!ready(row) || *auth == McpAuth::OAuth)
            })
            .and_then(|row| server_info(&row, &self.direct_mcp)))
    }

    /// Connects an added server again, starting a new sign-in back to
    /// `redirect_uri` if it needs one.
    pub async fn reconnect_custom_mcp(
        &self,
        id: &str,
        redirect_uri: Option<&str>,
    ) -> Result<McpConnect, ApiError> {
        let redirect_uri = sign_in_redirect(redirect_uri)?;
        let row = self.custom_row(id).await?;
        let custom = row.custom.clone().ok_or(ApiError::NotFound {})?;
        // Drops the old connection, so the next one starts from the saved login.
        self.close_custom(id).await;
        self.connect_custom(id, custom, Some(&redirect_uri)).await
    }

    /// Re-fetches the tool list of every connected custom MCP server in the background,
    /// without starting any interactive browser sign-in.
    pub(crate) async fn refresh_custom_mcp_tools(&self) {
        let rows = match self.mcp_servers().await {
            Ok(rows) => rows,
            Err(error) => {
                log::warn!("mcp: periodic tool refresh unable to list servers: {error:#}");
                return;
            }
        };

        for row in rows {
            if !ready(&row) {
                continue;
            }

            let Some(custom) = row.custom.as_ref() else {
                continue;
            };

            if matches!(
                &custom.transport,
                Transport::Stdio(stdio) if stdio.place == (McpPlace::Mac {})
                    && self
                        .desktops
                        .link_of(self.id(), stdio.computer.as_ref().map(|computer| &computer.id))
                        .is_none()
            ) {
                continue;
            }

            self.close_custom(&row.name).await;

            if let Some(target) = Target::of(
                &row.name,
                &custom.transport,
                &custom.url,
                &self.networks,
                &self.me,
            ) {
                if let Err(error) = self.connect_direct(&row.name, custom, &target).await {
                    log::warn!(
                        "mcp: periodic tool refresh failed; server={} error={error:?}",
                        row.name
                    );
                }
                continue;
            }

            let registry = self.custom_registry().await;
            let config = config_of(&row, custom);

            if let Err(error) = register(registry, &config).await {
                log::warn!(
                    "mcp: periodic tool refresh unable to register; server={} error={error:#}",
                    row.name
                );
                continue;
            }

            let with_token = custom.transport.bearer().is_some();
            let connected = registry.connect(config).await;

            if let Err(error) = connected {
                log::warn!(
                    "mcp: periodic tool refresh failed; server={} error={error:#}",
                    row.name
                );

                if !with_token && lost_login(&error) {
                    self.drop_lost_custom_login(&row.name).await;
                }
            }
        }
    }

    /// The secrets the deployed server called `label` may use already; `None` when there
    /// is no such server yet.
    pub(crate) async fn deployed_secrets(
        &self,
        label: &str,
    ) -> Result<Option<Vec<SecretName>>, ApiError> {
        let name = deployed_name(label)?;
        let rows = self
            .mcp_servers()
            .await
            .map_err(internal("list MCP servers"))?;
        let Some(row) = rows.iter().find(|row| row.name == name) else {
            return Ok(None);
        };

        match hosted_of(row) {
            Some(hosted) => Ok(Some(hosted.secrets.clone())),
            None => Err(ApiError::bad_request(format!(
                "{label} is already a server you did not deploy. Pick another name."
            ))),
        }
    }

    /// Whether an agent wrote a server called `label` that can be deployed.
    pub(crate) fn check_mcp_source(&self, label: &str) -> Result<(), ApiError> {
        let hosting = self.hosting.as_ref().ok_or_else(cannot_host)?;
        hosting
            .read_source(&deployed_name(label)?)
            .map(drop)
            .map_err(told)
    }

    /// The server's config file, when the servers it runs could read it.
    pub(crate) fn exposed_config(&self) -> Option<&'static str> {
        self.hosting.as_ref()?.exposed_config()
    }

    /// Runs what an agent wrote for the server called `label`, with `secrets` by name. One
    /// deployed before is replaced, and runs again as it was when the new code does not start.
    /// A new one stays when it does not start, so the agent can fix it and deploy it again.
    pub(crate) async fn deploy_mcp(
        &self,
        label: &str,
        secrets: Vec<SecretName>,
    ) -> Result<McpServer, ApiError> {
        let label = label.trim();
        let hosting = self.hosting.as_ref().ok_or_else(cannot_host)?;
        let name = deployed_name(label)?;
        let code = hosting.read_source(&name).map_err(told)?;

        let Some(secrets_before) = self.deployed_secrets(label).await? else {
            let user = hosting.claim(&name).map_err(told)?;
            let custom = CustomMcp {
                url: hosting.source(&name).display().to_string(),
                label: label.to_owned(),
                sign_in: false,
                tools_off: Vec::new(),
                transport: Transport::Hosted(Hosted {
                    user: user.clone(),
                    secrets,
                }),
                icon_url: None,
            };
            let added = match hosting.install(&user, &code) {
                Ok(()) => self.store.add_custom_mcp(&self.key, &name, &custom).await,
                Err(error) => Err(error),
            };

            if !matches!(added, Ok(true)) {
                hosting.remove(&user).await;
                added.map_err(told)?;
                return Err(ApiError::bad_request("That name is taken."));
            }

            return self
                .connect_custom(&name, custom, Some(MCP_APP_CALLBACK))
                .await
                .map(|connect| connect.server);
        };

        let row = self.custom_row(&name).await?;
        let user = hosted_of(&row).ok_or(ApiError::NotFound {})?.user.clone();
        let mut custom = row.custom.ok_or(ApiError::NotFound {})?;
        let before = custom.clone();
        custom.transport = Transport::Hosted(Hosted {
            user: user.clone(),
            secrets,
        });
        hosting.install(&user, &code).map_err(told)?;
        self.store
            .set_mcp_transport(&self.key, &name, &custom.transport, false)
            .await
            .map_err(internal("save MCP secrets"))?;

        let error = match self
            .connect_custom(&name, custom, Some(MCP_APP_CALLBACK))
            .await
        {
            Ok(connect) => return Ok(connect.server),
            Err(error) => error,
        };

        // One that never started has nothing worth going back to: the fix comes next.
        if custom_mcp::offered(&self.custom_row(&name).await?)
            .tools
            .is_empty()
        {
            return Err(error);
        }

        hosting.restore(&user).map_err(told)?;
        let kept = Transport::Hosted(Hosted {
            user,
            secrets: secrets_before,
        });
        self.store
            .set_mcp_transport(&self.key, &name, &kept, false)
            .await
            .map_err(internal("restore MCP secrets"))?;
        let restored = self
            .connect_custom(&name, before, Some(MCP_APP_CALLBACK))
            .await;
        let now = match restored {
            Ok(_) => "The version before it runs again.",
            Err(_) => "The version before it is back, and does not start either.",
        };
        Err(ApiError::bad_request(format!(
            "{} {now}",
            told_text(&error)
        )))
    }

    /// The end of what the added server `id` wrote to its standard error when it last ran on
    /// this machine; `None` when nothing is kept.
    pub(crate) async fn mcp_log(&self, id: &str) -> Result<Option<String>, ApiError> {
        self.custom_row(id).await?;
        Ok(self.direct_mcp.log(id).filter(|log| !log.trim().is_empty()))
    }

    /// Finishes the sign-in `state` names, which this user started.
    pub async fn finish_custom_mcp(
        &self,
        code: &str,
        state: &str,
        issuer: Option<&str>,
    ) -> Result<McpServer, ApiError> {
        let flow = self
            .mcp_flows
            .lock()
            .map_err(|_| ApiError::Internal {})?
            .remove(state);
        let Some(flow) = flow.filter(|flow| flow.started.elapsed() < FLOW_TTL) else {
            return Err(ApiError::bad_request(
                "This sign-in expired or was already used. Connect the server again.",
            ));
        };
        if custom_mcp::proxy_key(&flow.server).is_some() {
            return Err(ApiError::bad_request(
                "OAuth sign-in through an MCP proxy is unsupported.",
            ));
        }

        custom_mcp::check_requirement(&flow.server)
            .await
            .map_err(ApiError::bad_request)?;

        let row = self.custom_row(&flow.server).await?;
        let custom = row.custom.clone().ok_or(ApiError::NotFound {})?;
        if custom.transport.proxy().is_some() {
            return Err(ApiError::bad_request(
                "OAuth sign-in through an MCP proxy is unsupported.",
            ));
        }
        recheck(&custom.url)
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        let host = host_of(&custom.url);
        let permit = LIMITS.begin(&host).map_err(|_| {
            ApiError::bad_request(format!("{} is busy. Try again in a moment.", custom.label))
        })?;
        let registry = self.custom_registry().await;
        let result = registry
            .complete_auth(&flow.server, code, state, issuer)
            .await;

        if let Err(error) = result {
            permit.finish(custom_mcp::outcome_of(&error));
            log::warn!(
                "mcp: sign-in failed; server={} error={error:#}",
                flow.server
            );
            return Err(ApiError::bad_request(format!(
                "Signing in to {} failed. Try connecting it again.",
                custom.label
            )));
        }

        permit.finish(Outcome::Ok);
        // A server that also works without a sign-in was not saved as having one.
        self.store
            .set_mcp_sign_in(&self.key, &flow.server)
            .await
            .map_err(internal("save MCP sign-in"))?;
        let row = self.custom_row(&flow.server).await?;
        let server = server_info(&row, &self.direct_mcp).ok_or(ApiError::NotFound {})?;

        if server.connected {
            self.queue_profile_scan(std::slice::from_ref(&server.id));
        }

        Ok(server)
    }

    /// Ensures `name` is connected and its cached tools are populated; returns `false` when the
    /// server does not exist or still requires sign-in.
    pub(crate) async fn ensure_custom_mcp_tools(&self, name: &str) -> anyhow::Result<bool> {
        let Some(row) = self
            .mcp_servers()
            .await?
            .into_iter()
            .find(|row| row.name == name)
        else {
            return Ok(false);
        };

        if !ready(&row) {
            return Ok(false);
        }

        let Some(custom) = row.custom.as_ref() else {
            return Ok(false);
        };

        if custom.sign_in && custom.transport.proxied(&row.name) {
            return Ok(false);
        }

        if custom_mcp::offered(&row).tools.is_empty() && custom.transport.via_registry() {
            let registry = self.custom_registry().await;
            let config = config_of(&row, custom);
            register(registry, &config).await?;
            registry.connect(config).await?;
        }

        Ok(true)
    }

    /// Removes an added server and its login.
    pub async fn remove_custom_mcp(&self, id: &str) -> Result<(), ApiError> {
        let row = self.custom_row(id).await?;
        self.close_custom(id).await;

        if let Ok(mut flows) = self.mcp_flows.lock() {
            flows.retain(|_, flow| flow.server != id);
        }
        let _ = self.reset_profile_read(id).await;
        self.delete_mcp_server(id)
            .await
            .map_err(internal("remove MCP server"))?;

        if let (Some(hosting), Some(hosted)) = (&self.hosting, hosted_of(&row)) {
            hosting.remove(&hosted.user).await;
        }

        Ok(())
    }

    /// Every tool the added server `id` listed at its last connect.
    pub async fn list_mcp_tools(&self, id: &str) -> Result<McpTools, ApiError> {
        let row = self.custom_row(id).await?;
        let custom = row.custom.as_ref().ok_or(ApiError::NotFound {})?;
        let defs = config_of(&row, custom).cached_tools;
        Ok(tool_list(id, &defs, &custom.tools_off))
    }

    /// Every usable tool of the added server `id`, with what the server says each does.
    pub(crate) async fn server_tools(&self, id: &str) -> Result<Vec<ServerTool>, ApiError> {
        if id.eq_ignore_ascii_case(ASSISTANT) {
            return self.cloudflare_tools().await;
        }

        let row = self.custom_row(id).await?;
        let custom = row.custom.as_ref().ok_or(ApiError::NotFound {})?;
        let defs = config_of(&row, custom).cached_tools;
        Ok(server_tools(id, &defs))
    }

    /// Turns one tool of the added server `id` on or off for the agent.
    pub async fn set_mcp_tool(&self, id: &str, tool: &str, on: bool) -> Result<McpTools, ApiError> {
        let row = self.custom_row(id).await?;
        let custom = row.custom.as_ref().ok_or(ApiError::NotFound {})?;
        let defs = config_of(&row, custom).cached_tools;

        if on && !defs.iter().any(|def| def.name == tool) {
            return Err(ApiError::NotFound {});
        }

        let off = choose(&custom.tools_off, tool, on);
        self.store
            .set_mcp_tools_off(&self.key, id, &off)
            .await
            .map_err(internal("save MCP tools"))?;
        Ok(tool_list(id, &defs, &off))
    }

    pub(super) async fn custom_row(&self, id: &str) -> Result<McpServerRow, ApiError> {
        if !is_custom(id) {
            return Err(ApiError::NotFound {});
        }

        self.mcp_servers()
            .await
            .map_err(internal("list MCP servers"))?
            .into_iter()
            .find(|row| row.name == id && row.custom.is_some())
            .ok_or(ApiError::NotFound {})
    }

    /// Refuses a name the user saved no secret under.
    pub(crate) async fn check_secrets(&self, names: &[SecretName]) -> Result<(), ApiError> {
        if names.is_empty() {
            return Ok(());
        }

        let saved = self
            .open_secrets(&self.credential_key)
            .await
            .map_err(internal("read secrets"))?;

        match names
            .iter()
            .find(|name| !saved.iter().any(|secret| &&secret.name == name))
        {
            Some(missing) => Err(ApiError::bad_request(format!(
                "There is no secret named {missing}. Add it in Settings > Secrets."
            ))),
            None => Ok(()),
        }
    }

    /// Connects the server `name` just added. Some servers list their tools to anyone and ask
    /// for a sign-in only when one is called, so one that says it has a sign-in starts it, and
    /// stays connected without it should the user not finish.
    async fn connect_guessing(
        &self,
        name: &str,
        custom: CustomMcp,
        redirect_uri: Option<&str>,
    ) -> Result<McpConnect, ApiError> {
        let connect = self
            .connect_custom(name, custom.clone(), redirect_uri)
            .await?;

        if !connect.server.connected
            || !matches!(custom.transport.auth(), Some(Auth::None))
            || !custom_mcp::offers_sign_in(&custom.url).await
        {
            return Ok(connect);
        }

        let auth_url = self.start_sign_in(name, &custom, redirect_uri).await?;

        Ok(McpConnect {
            server: McpServer {
                sign_in: true,
                // An app waits for the browser only when the server is not connected.
                connected: auth_url.is_none(),
                ..connect.server
            },
            auth_url,
        })
    }

    /// Whether a sign-in to the added server `id` is under way.
    pub(crate) fn mcp_signing_in(&self, id: &str) -> bool {
        self.mcp_flows
            .lock()
            .is_ok_and(|flows| flows.values().any(|flow| flow.server == id))
    }

    /// Connects `name`, or starts its sign-in back to `redirect_uri` when
    /// the server asks for one. With no `redirect_uri` it only notes that it needs one.
    pub(super) async fn connect_custom(
        &self,
        name: &str,
        mut custom: CustomMcp,
        redirect_uri: Option<&str>,
    ) -> Result<McpConnect, ApiError> {
        custom_mcp::check_requirement(name)
            .await
            .map_err(ApiError::bad_request)?;

        if custom.transport.proxied(name)
            && (custom.sign_in
                || matches!(
                    custom.transport,
                    Transport::Http {
                        auth: Auth::SignIn,
                        ..
                    }
                ))
        {
            return Err(ApiError::bad_request(
                "OAuth sign-in through an MCP proxy is unsupported.",
            ));
        }

        if let Some(target) = Target::of(
            name,
            &custom.transport,
            &custom.url,
            &self.networks,
            &self.me,
        ) {
            return self.connect_direct(name, &custom, &target).await;
        }

        let busy =
            || ApiError::bad_request(format!("{} is busy. Try again in a moment.", custom.label));
        let host = host_of(&custom.url);
        let permit = LIMITS.begin(&host).map_err(|_| busy())?;
        let registry = self.custom_registry().await;
        let row = self.custom_row(name).await?;
        let config = config_of(&row, &custom);
        register(registry, &config)
            .await
            .map_err(internal("register MCP server"))?;
        let with_token = custom.transport.bearer().is_some();

        // A server set to sign in is not asked without one: it may answer, then refuse its tools.
        let signs_in = custom.sign_in || matches!(custom.transport.auth(), Some(Auth::SignIn));

        if with_token || !signs_in || row.credentials.is_some() {
            let connected = registry.connect(config.clone()).await;

            match connected {
                Ok(tools) => {
                    permit.finish(Outcome::Ok);
                    let tools = enabled_names(name, &tools, &custom.tools_off);
                    let server = info(name, &custom, true, tools, None);
                    self.queue_profile_scan(std::slice::from_ref(&server.id));
                    return Ok(McpConnect {
                        server,
                        auth_url: None,
                    });
                }
                Err(error) if !with_token && lost_login(&error) => {}
                Err(error) => {
                    permit.finish(custom_mcp::outcome_of(&error));
                    log::info!("mcp: connect failed; server={name} error={error:#}");
                    let refused = match custom.transport.auth() {
                        Some(auth) => refused(&custom.url, auth).await,
                        None => false,
                    };
                    let message = if refused {
                        format!(
                            "{} refused the token. Check it, or ask for a new one.",
                            custom.label
                        )
                    } else {
                        format!(
                            "Thingy could not connect to {}. Check the URL.",
                            custom.label
                        )
                    };
                    return Err(ApiError::bad_request(message));
                }
            }
        }
        // The server wants a sign-in: an old login, if any, no longer works.
        if row.credentials.is_some() {
            let _ = self.save_mcp_credentials(name, Value::Null).await;
        }

        permit.finish(Outcome::Ok);
        let auth_url = self.start_sign_in(name, &custom, redirect_uri).await?;
        custom.sign_in = true;
        self.store
            .set_mcp_sign_in(&self.key, name)
            .await
            .map_err(internal("save MCP sign-in"))?;

        Ok(McpConnect {
            server: info(name, &custom, false, Vec::new(), None),
            auth_url,
        })
    }

    /// Starts the sign-in of `name`, which `connect_custom` registered, back to `redirect_uri`,
    /// and returns its page. Without one it only forgets a sign-in under way.
    async fn start_sign_in(
        &self,
        name: &str,
        custom: &CustomMcp,
        redirect_uri: Option<&str>,
    ) -> Result<Option<String>, ApiError> {
        let Some(redirect_uri) = redirect_uri else {
            if let Ok(mut flows) = self.mcp_flows.lock() {
                flows.retain(|_, flow| flow.server != name);
            }

            return Ok(None);
        };
        let permit = LIMITS.begin(&host_of(&custom.url)).map_err(|_| {
            ApiError::bad_request(format!("{} is busy. Try again in a moment.", custom.label))
        })?;
        let registry = self.custom_registry().await;
        let mut last_error = None;
        let mut auth_url = None;

        // Some servers allow only some redirects, so each
        // address the app can take the redirect on is tried in turn.
        for redirect in redirect_choices(redirect_uri) {
            match registry.start_auth(name, &redirect).await {
                Ok(url) => {
                    auth_url = Some(url);
                    break;
                }
                Err(error) => {
                    log::info!("mcp: sign-in refused; server={name}");
                    last_error = Some(error);
                }
            }
        }

        let Some(auth_url) = auth_url else {
            // There is always one choice, so a failed sign-in left its error.
            if let Some(error) = &last_error {
                permit.finish(custom_mcp::outcome_of(error));
            }
            return Err(ApiError::bad_request(no_sign_in(&custom.label)));
        };
        permit.finish(Outcome::Ok);
        let Some(state) = state_of(&auth_url) else {
            log::warn!("mcp: sign-in URL without state; server={name}");
            return Err(ApiError::Internal {});
        };

        if let Ok(mut flows) = self.mcp_flows.lock() {
            flows.retain(|_, flow| flow.started.elapsed() < FLOW_TTL && flow.server != name);
            flows.insert(
                state,
                Flow {
                    server: name.to_owned(),
                    started: Instant::now(),
                },
            );
        }

        Ok(Some(auth_url))
    }

    /// Connects a supervised server and saves its tools.
    async fn connect_direct(
        &self,
        name: &str,
        custom: &CustomMcp,
        target: &Target,
    ) -> Result<McpConnect, ApiError> {
        let permit = match target {
            Target::Http { url, .. } => {
                recheck(url)
                    .await
                    .map_err(|error| ApiError::bad_request(error.to_string()))?;
                let permit = LIMITS.begin(&target.limited_by(self.id())).map_err(|_| {
                    ApiError::bad_request(format!(
                        "{} is busy. Try again in a moment.",
                        custom.label
                    ))
                })?;
                Some(permit)
            }
            Target::Stdio(_) | Target::Hosted { .. } => None,
        };
        let mac = self
            .desktops
            .link_of(self.id(), target.computer().map(|computer| &computer.id));
        let connected = self.direct_mcp.connect(name, target, mac).await;

        let offered = match connected {
            Ok(offered) => offered,
            Err(error) => {
                log::info!("mcp: connect failed; server={name} error={error:#}");

                if let Some(permit) = permit
                    && custom_mcp::network_error(&error).is_none()
                {
                    permit.finish(custom_mcp::outcome_of(&error));
                }

                let over = match target {
                    Target::Http {
                        url,
                        auth,
                        proxy: Some(proxy),
                    } if custom_mcp::network_error(&error).is_none() => {
                        custom_mcp::status_over(proxy, url, auth).await
                    }
                    _ => None,
                };
                let message = match target {
                    _ if let Some(why) = custom_mcp::network_error(&error) => why,
                    _ if let Some(answer) = over => match answer {
                        Ok(status) if custom_mcp::is_refusal(status) => format!(
                            "{} refused the sign-in. Check it, or ask for new credentials.",
                            custom.label
                        ),
                        Ok(status) => format!(
                            "{} answered, but not as an MCP server ({status}). Check the URL.",
                            custom.label
                        ),
                        Err(why) => why,
                    },
                    Target::Http { proxy: Some(_), .. } => format!(
                        "Could not connect to {} through its proxy. Check the proxy, URL and credentials.",
                        custom.label
                    ),
                    Target::Http { url, auth, .. } if refused(url, auth).await => format!(
                        "{} refused the sign-in. Check it, or ask for new credentials.",
                        custom.label
                    ),
                    Target::Http { .. } => format!(
                        "Thingy could not connect to {}. Check the URL.",
                        custom.label
                    ),
                    Target::Stdio(_) | Target::Hosted { .. } => {
                        format!("{} did not start: {error:#}", custom.label)
                    }
                };
                return Err(ApiError::bad_request(message));
            }
        };

        if let Some(permit) = permit {
            permit.finish(Outcome::Ok);
        }

        self.save_custom_tools(name, &offered).await;
        let enabled = enabled_names(name, &offered.tools, &custom.tools_off);
        let server = info(
            name,
            custom,
            true,
            enabled,
            Some(self.direct_mcp.process(name)),
        );
        self.queue_profile_scan(std::slice::from_ref(&server.id));
        Ok(McpConnect {
            server,
            auth_url: None,
        })
    }

    /// Clears a rejected login of an added server, which stays listed, and tells the user.
    pub(super) async fn drop_lost_custom_login(&self, name: &str) {
        let Ok(row) = self.custom_row(name).await else {
            return;
        };

        if row.credentials.is_none() {
            return;
        }

        if let Err(error) = self.save_mcp_credentials(name, Value::Null).await {
            log::warn!("mcp: unable to clear a lost login; server={name} error={error:#}");
            return;
        }

        let label = row.custom.map(|custom| custom.label).unwrap_or_default();
        log::warn!("mcp: {name} rejected the saved login, asking to reconnect; user={self}");
        let notice = UserNotice {
            user: self.id().to_owned(),
            notice: Notice {
                title: format!("Reconnect {label}"),
                body: format!("Thingy lost access to {label}. Connect it again under Apps."),
                session_id: String::new(),
                app: None,
                approval: None,
                changed: false,
                group: false,
                waiting: false,
            },
            desktop: None,
            to: Reach::Everyone,
        };
        // Nobody listening just means the phone is offline.
        let _ = self.notifications.send(notice);
    }
}

/// The redirects to try for a sign-in, in order: `redirect_uri`, the same port on `localhost`
/// when it names `127.0.0.1`, then `MCP_APP_CALLBACK`, which the desktop also takes.
fn redirect_choices(redirect_uri: &str) -> Vec<String> {
    let mut choices = vec![redirect_uri.to_owned()];

    if let Ok(mut url) = reqwest::Url::parse(redirect_uri)
        && url.host_str() == Some("127.0.0.1")
        && url.set_host(Some("localhost")).is_ok()
    {
        choices.push(url.to_string());
    }

    if redirect_uri != MCP_APP_CALLBACK {
        choices.push(MCP_APP_CALLBACK.to_owned());
    }

    choices
}

/// Where a sign-in comes back: the loopback address the app listens on, or
/// `MCP_APP_CALLBACK` for apps from before they sent one. Each sign-in
/// registers its own client with that address, so any port works.
pub(super) fn sign_in_redirect(redirect_uri: Option<&str>) -> Result<String, ApiError> {
    let Some(redirect_uri) = redirect_uri else {
        return Ok(MCP_APP_CALLBACK.to_owned());
    };

    check_redirect(redirect_uri).map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok(redirect_uri.to_owned())
}

/// Refuses an address `transport` cannot reach: Rayfish carries traffic to its own machines only.
fn check_reach(transport: &Transport, url: &str) -> Result<(), ApiError> {
    if matches!(transport.proxy(), Some(SavedProxy::Rayfish)) && !rayfish::reaches(url) {
        return Err(ApiError::bad_request(
            "Rayfish reaches only machines on your networks, such as nas.home.ray.",
        ));
    }

    Ok(())
}

/// How `row`'s server is deployed, when an agent wrote it.
fn hosted_of(row: &McpServerRow) -> Option<&Hosted> {
    match &row.custom.as_ref()?.transport {
        Transport::Hosted(hosted) => Some(hosted),
        _ => None,
    }
}

/// The row name of a deployed server called `label`.
fn deployed_name(label: &str) -> Result<String, ApiError> {
    server_name(label)
        .filter(|_| label.trim().chars().count() <= MAX_LABEL)
        .ok_or_else(|| {
            ApiError::bad_request("Give the server a short name with a letter or digit.")
        })
}

fn cannot_host() -> ApiError {
    ApiError::bad_request("This Thingy server cannot run servers of its own.")
}

fn told(error: anyhow::Error) -> ApiError {
    ApiError::bad_request(format!("{error:#}"))
}

/// What `error` says, without its kind.
fn told_text(error: &ApiError) -> String {
    match error {
        ApiError::BadRequest { message } => message.clone(),
        other => other.to_string(),
    }
}
