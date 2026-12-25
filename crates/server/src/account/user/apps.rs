//! The app catalog as one user sees it: their Composio accounts and MCP servers.

use super::User;
use crate::{
    apps::permissions::{self, ServerHints, ServerTool, ToolSlug},
    apps::{
        CATALOG, Composio, ComposioSettings, TOOLS_TIMEOUT, catalog_app, connect_url,
        connected_slugs, custom_mcp, internal, mcp_app, shelf, telegram, tool_hint, valid_slug,
    },
    protocol::{ApiError, AppAccount, AppIntegration, AppKind, ComposioIntegration, ConnectLink},
    store::Feed,
};
use anyhow::Result;
use flashmind::{
    tools::composio::{ComposioClient, make_composio_tool_wrappers},
    types::Tool,
};
use futures::future::join_all;
use secrecy::{ExposeSecret, SecretString};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

/// How long live mode waits for Composio to list the user's connected apps.
const CONNECTED_WAIT: Duration = Duration::from_millis(1500);

/// How long a turn waits for every app's tools: a first read of the full list, then the
/// catalog's own when that fails.
const APP_TOOLS_WAIT: Duration = TOOLS_TIMEOUT.saturating_mul(2);

/// The Composio tools of a user's connected apps.
#[derive(Default)]
pub struct AppTools {
    pub tools: Vec<Arc<dyn Tool>>,
    /// Slugs whose Composio tags say they create or destroy something.
    pub(crate) hinted: HashSet<ToolSlug>,
    /// What Composio says of each tool: that it only reads, or can destroy.
    pub(crate) said: ServerHints,
    /// Each connected app, whose tools load on demand when it has many.
    pub(crate) groups: Vec<shelf::Group>,
}

/// Provider name in `user_integrations` for a user's Composio Platform API key.
const COMPOSIO_PROVIDER: &str = "composio";

pub(super) fn key_last4(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let start = chars.len().saturating_sub(4);
    chars[start..].iter().collect()
}

impl User {
    /// The Composio instance for this user, built from their own saved Platform API key.
    pub async fn composio_instance(&self) -> Option<Arc<Composio>> {
        let mut slot = self.user_composio.lock().await;

        if let Some(cached) = slot.as_ref() {
            return cached.clone();
        }

        let loaded = match self
            .store
            .get_integration(&self.key, &self.credential_key, COMPOSIO_PROVIDER)
            .await
        {
            Ok(Some((key, _))) => Some(Arc::new(Composio::new(ComposioSettings {
                key,
                callback_url: self.composio_callback_url.clone(),
            }))),
            Ok(None) => None,
            Err(error) => {
                log::warn!("apps: unable to open user Composio key: {error:#}; user={self}");
                None
            }
        };
        *slot = Some(loaded.clone());
        loaded
    }

    /// A Composio client acting for the user, if they have configured their own key.
    pub async fn composio_client(&self) -> Option<Arc<ComposioClient>> {
        let composio = self.composio_instance().await?;
        Some(self.client_for(&composio))
    }

    /// Whether Composio Platform is configured for this user (never returns the key).
    pub async fn composio_integration(&self) -> Result<ComposioIntegration, ApiError> {
        let last4 = self
            .store
            .get_integration_last4(&self.key, COMPOSIO_PROVIDER)
            .await
            .map_err(internal("read Composio integration"))?;

        Ok(ComposioIntegration {
            configured: last4.is_some(),
            user_key: last4.is_some(),
            last4,
        })
    }

    /// Saves or clears the user's own Composio Platform API key after verifying it live.
    pub async fn set_composio_integration(
        &self,
        api_key: Option<SecretString>,
    ) -> Result<ComposioIntegration, ApiError> {
        let trimmed = api_key
            .map(|s| s.expose_secret().trim().to_owned())
            .filter(|s| !s.is_empty());

        let Some(raw) = trimmed else {
            self.store
                .delete_integration(&self.key, COMPOSIO_PROVIDER)
                .await
                .map_err(internal("remove Composio key"))?;
            *self.user_composio.lock().await = Some(None);
            return self.composio_integration().await;
        };

        let secret = SecretString::from(raw.clone());
        let candidate = Arc::new(Composio::new(ComposioSettings {
            key: secret.clone(),
            callback_url: self.composio_callback_url.clone(),
        }));

        match candidate.verify_key().await {
            Ok(true) => {}
            Ok(false) => {
                return Err(ApiError::bad_request(
                    "Composio rejected that API key. Check that it is a valid Platform API key.",
                ));
            }
            Err(error) => {
                log::warn!("apps: unable to verify Composio key: {error:#}");
                return Err(ApiError::bad_request(
                    "Could not reach Composio to verify that API key. Try again in a moment.",
                ));
            }
        }

        let last4 = key_last4(&raw);
        self.store
            .save_integration(
                &self.key,
                &self.credential_key,
                COMPOSIO_PROVIDER,
                &secret,
                &last4,
            )
            .await
            .map_err(internal("save Composio key"))?;
        *self.user_composio.lock().await = Some(Some(candidate));
        Ok(ComposioIntegration {
            configured: true,
            user_key: true,
            last4: Some(last4),
        })
    }

    fn client_for(&self, composio: &Composio) -> Arc<ComposioClient> {
        let key = composio.settings.key.expose_secret();
        Arc::new(
            ComposioClient::new(key.to_owned(), None, None)
                .with_entity_id(self.external_id().to_owned()),
        )
    }

    /// Agent tools for the user's connected Composio toolkits; a failing Composio gives none.
    pub async fn app_tools(&self) -> AppTools {
        self.app_tools_for(None).await
    }

    /// Agent tools for the user's connected Composio toolkits, optionally restricted to `allowed`.
    pub async fn app_tools_for(&self, allowed: Option<&HashSet<String>>) -> AppTools {
        if let Some(allowed) = allowed
            && allowed.is_empty()
        {
            return AppTools::default();
        }

        let Some(composio) = self.composio_instance().await else {
            return AppTools::default();
        };
        let client = self.client_for(&composio);
        let fetch = async {
            let connected = connected_slugs(&client, self.external_id()).await?;
            let slugs: Vec<String> = connected
                .into_iter()
                .filter(|slug| allowed.is_none_or(|set| set.contains(slug.as_str())))
                .filter(|slug| valid_slug(slug))
                .collect();
            let dynamic_slugs: Vec<String> = slugs
                .iter()
                .filter(|slug| catalog_app(slug).is_none())
                .cloned()
                .collect();

            let (listed, dynamic_meta) = tokio::join!(
                join_all(slugs.iter().map(|slug| {
                    let composio = composio.clone();
                    async move { (slug.clone(), composio.toolkit_tools(slug).await) }
                })),
                async {
                    if dynamic_slugs.is_empty() {
                        HashMap::new()
                    } else {
                        composio.toolkits_for(&dynamic_slugs).await
                    }
                }
            );

            let mut defs = Vec::new();
            let mut said = ServerHints::new();
            let mut groups = Vec::new();

            for (slug, result) in listed {
                let toolkit_defs = match result {
                    Ok(list) => list,
                    Err(error) => {
                        log::warn!("apps: unable to list {slug} tools: {error:#}");
                        continue;
                    }
                };

                if toolkit_defs.is_empty() {
                    continue;
                }

                let mut member_slugs = HashSet::with_capacity(toolkit_defs.len());

                for def in &toolkit_defs {
                    let tool_slug = ToolSlug::new(&def.slug);
                    member_slugs.insert(tool_slug.as_ref().to_owned());

                    if let Some(hint) = tool_hint(&def.tags) {
                        said.insert(tool_slug, hint);
                    }
                }

                if let Some(app) = catalog_app(&slug) {
                    groups.push(shelf::Group::catalog(app, member_slugs));
                    defs.extend(toolkit_defs);
                    continue;
                }

                let info = dynamic_meta.get(&slug);
                let label = info
                    .map(|i| i.name.clone())
                    .unwrap_or_else(|| permissions::capitalize(&slug.replace(['_', '-'], " ")));
                let about = info.map(|i| i.description.clone()).unwrap_or_default();
                groups.push(shelf::Group::composio_dynamic(
                    &slug,
                    &label,
                    about,
                    member_slugs,
                ));
                defs.extend(toolkit_defs);
            }

            Ok::<_, anyhow::Error>((defs, said, groups))
        };

        match tokio::time::timeout(APP_TOOLS_WAIT, fetch).await {
            Ok(Ok((defs, said, groups))) => AppTools {
                hinted: defs
                    .iter()
                    .filter(|def| permissions::hinted_to_act(&def.tags))
                    .map(|def| ToolSlug::new(&def.slug))
                    .collect(),
                tools: make_composio_tool_wrappers(&client, &defs),
                said,
                groups,
            },
            Ok(Err(error)) => {
                log::warn!("apps: unable to list Composio tools: {error:#}");
                AppTools::default()
            }
            Err(_) => {
                log::warn!("apps: listing Composio tools timed out");
                AppTools::default()
            }
        }
    }

    /// Whether a Composio app is connected; `None` without Composio or an answer.
    pub async fn composio_connected(&self) -> Option<bool> {
        let client = self.composio_client().await?;

        match connected_slugs(&client, self.external_id()).await {
            Ok(slugs) => Some(!slugs.is_empty()),
            Err(error) => {
                log::warn!("apps: unable to list connected accounts: {error:#}");
                None
            }
        }
    }

    /// The user's connected feeds from Composio and MCP; an outage leaves its feeds out.
    pub async fn feeds(&self) -> Vec<Feed> {
        let mut connected = HashSet::new();

        if let Some(client) = self.composio_client().await {
            match connected_slugs(&client, self.external_id()).await {
                Ok(slugs) => connected.extend(slugs),
                Err(error) => log::warn!("apps: unable to list connected accounts: {error:#}"),
            }
        }

        match self.mcp_connected().await {
            Ok(servers) => connected.extend(servers),
            Err(error) => log::warn!("apps: unable to list MCP servers: {error:#}"),
        }

        Feed::ALL
            .into_iter()
            .filter(|feed| connected.contains(feed.as_ref()))
            .collect()
    }

    /// The names of the apps and servers the user connected, such as
    /// Fastmail, for live mode to send their work to them. Composio gets
    /// `CONNECTED_WAIT` to answer; an outage leaves its apps out.
    pub async fn connected_app_names(&self) -> Vec<String> {
        let composio = async {
            let client = self.composio_client().await?;

            match tokio::time::timeout(CONNECTED_WAIT, connected_slugs(&client, self.external_id()))
                .await
            {
                Ok(Ok(slugs)) => Some(slugs),
                Ok(Err(error)) => {
                    log::warn!("apps: unable to list connected accounts: {error:#}");
                    None
                }
                Err(_) => {
                    log::warn!("apps: listing connected accounts took too long");
                    None
                }
            }
        };
        let (composio, catalog_mcp, rows) =
            tokio::join!(composio, self.mcp_connected(), self.mcp_servers());
        let mut connected = composio.unwrap_or_default();

        match catalog_mcp {
            Ok(servers) => connected.extend(servers),
            Err(error) => log::warn!("apps: unable to list MCP servers: {error:#}"),
        }

        let mut names: Vec<String> = CATALOG
            .iter()
            .filter(|app| connected.contains(app.slug))
            .map(|app| app.name.to_owned())
            .collect();
        let mut dynamic: Vec<String> = connected
            .iter()
            .filter(|slug| catalog_app(slug).is_none() && valid_slug(slug))
            .map(|slug| permissions::capitalize(&slug.replace(['_', '-'], " ")))
            .collect();
        dynamic.sort();
        names.extend(dynamic);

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

    /// The app catalog plus any dynamically connected Composio apps.
    pub async fn apps(&self) -> Result<Vec<AppIntegration>, ApiError> {
        self.apps_for(true).await
    }

    /// The app catalog plus any dynamically connected Composio apps.
    /// When `include_telegram` is false, `AppKind::Telegram` is omitted so older clients do not
    /// fail to decode an unknown enum variant.
    pub async fn apps_for(&self, include_telegram: bool) -> Result<Vec<AppIntegration>, ApiError> {
        // A Composio failure marks its apps unavailable instead of failing the list.
        let composio = self.composio_instance().await;
        let (connected, logos) = match &composio {
            Some(composio) => {
                let client = self.client_for(composio);
                let (connected, logos) = tokio::join!(
                    connected_slugs(&client, self.external_id()),
                    composio.logos()
                );
                let connected = connected
                    .map_err(|error| {
                        log::warn!("apps: unable to list connected accounts: {error:#}")
                    })
                    .ok();
                (connected, logos)
            }
            None => (None, HashMap::new()),
        };
        let composio_ok = connected.is_some();
        let connected = connected.unwrap_or_default();
        let connected_mcp = self
            .mcp_connected()
            .await
            .map_err(internal("list MCP servers"))?;
        let mut out: Vec<AppIntegration> = CATALOG
            .iter()
            .filter(|app| include_telegram || app.kind != (AppKind::Telegram {}))
            .map(|app| {
                let (configured, connected) = match app.kind {
                    AppKind::Composio {} => (composio_ok, connected.contains(app.slug)),
                    AppKind::Fastmail {} => (true, connected_mcp.contains(app.slug)),
                    AppKind::Telegram {} => {
                        (telegram::available(), connected_mcp.contains(app.slug))
                    }
                };
                AppIntegration {
                    slug: app.slug.to_owned(),
                    name: app.name.to_owned(),
                    description: app.description.to_owned(),
                    logo_url: logos.get(app.slug).cloned(),
                    connected,
                    configured,
                    kind: app.kind,
                    tool_count: None,
                }
            })
            .collect();

        let mut dynamic_slugs: Vec<String> = connected
            .iter()
            .filter(|slug| catalog_app(slug).is_none() && valid_slug(slug))
            .cloned()
            .collect();
        dynamic_slugs.sort();

        if !dynamic_slugs.is_empty()
            && let Some(composio) = composio.as_deref()
        {
            let meta = composio.toolkits_for(&dynamic_slugs).await;

            for slug in dynamic_slugs {
                let info = meta.get(&slug);
                let name = info
                    .map(|i| i.name.clone())
                    .unwrap_or_else(|| permissions::capitalize(&slug.replace(['_', '-'], " ")));
                let description = info.map(|i| i.description.clone()).unwrap_or_default();
                let logo_url = info.and_then(|i| i.logo_url.clone());
                out.push(AppIntegration {
                    slug,
                    name,
                    description,
                    logo_url,
                    connected: true,
                    configured: true,
                    kind: AppKind::Composio {},
                    tool_count: None,
                });
            }
        }

        // Populate tool counts for connected apps in parallel (Composio tool lists are cached 24h).
        let counts = join_all(out.iter().map(|app| async move {
            if !app.connected {
                return None;
            }

            match app.kind {
                AppKind::Composio {} => {
                    let offered = self.composio_toolkit_tools(&app.slug).await.ok();

                    if let Some(cat) = catalog_app(&app.slug) {
                        Some(permissions::app_tool_count(
                            cat,
                            offered.as_deref().unwrap_or(&[]),
                        ))
                    } else {
                        offered.map(|tools| u32::try_from(tools.len()).unwrap_or(u32::MAX))
                    }
                }
                AppKind::Fastmail {} => {
                    catalog_app(&app.slug).map(|cat| permissions::app_tool_count(cat, &[]))
                }
                AppKind::Telegram {} => {
                    let offered = self.telegram_server_tools().await.unwrap_or_default();
                    catalog_app(&app.slug).map(|cat| permissions::app_tool_count(cat, &offered))
                }
            }
        }))
        .await;

        for (app, count) in out.iter_mut().zip(counts) {
            app.tool_count = count;
        }

        Ok(out)
    }

    /// Searches available Composio apps (or popular ones when `query` is empty) plus Fastmail and Telegram.
    pub async fn search_apps(
        &self,
        query: &str,
        include_telegram: bool,
    ) -> Result<Vec<AppIntegration>, ApiError> {
        let trimmed = query.trim();
        let connected_mcp = self
            .mcp_connected()
            .await
            .map_err(internal("list MCP servers"))?;

        let composio = self.composio_instance().await;
        let (connected, found) = match &composio {
            Some(composio) => {
                let client = self.client_for(composio);
                let (connected, found) = tokio::join!(
                    connected_slugs(&client, self.external_id()),
                    composio.search_toolkits(trimmed, 30),
                );
                let connected = connected
                    .map_err(|error| {
                        log::warn!("apps: unable to list connected accounts: {error:#}")
                    })
                    .unwrap_or_default();
                let found = found.map_err(internal("search apps"))?;
                (connected, found)
            }
            None => (HashSet::new(), Vec::new()),
        };

        let mut out = Vec::with_capacity(found.len() + 2);
        let q_lower = trimmed.to_ascii_lowercase();

        if (q_lower.is_empty()
            || "fastmail".contains(&q_lower)
            || "email".contains(&q_lower)
            || "mail".contains(&q_lower))
            && let Some(fm) = catalog_app("fastmail")
        {
            out.push(AppIntegration {
                slug: fm.slug.to_owned(),
                name: fm.name.to_owned(),
                description: fm.description.to_owned(),
                logo_url: None,
                connected: connected_mcp.contains(fm.slug),
                configured: true,
                kind: fm.kind,
                tool_count: None,
            });
        }

        if include_telegram
            && (q_lower.is_empty()
                || "telegram".contains(&q_lower)
                || "messages".contains(&q_lower)
                || "chat".contains(&q_lower))
            && let Some(tg) = catalog_app(telegram::TELEGRAM)
        {
            out.push(AppIntegration {
                slug: tg.slug.to_owned(),
                name: tg.name.to_owned(),
                description: tg.description.to_owned(),
                logo_url: None,
                connected: connected_mcp.contains(tg.slug),
                configured: telegram::available(),
                kind: tg.kind,
                tool_count: None,
            });
        }

        for info in found {
            let description = catalog_app(&info.slug)
                .map(|app| app.description.to_owned())
                .unwrap_or(info.description);
            let name = catalog_app(&info.slug)
                .map(|app| app.name.to_owned())
                .unwrap_or(info.name);
            let is_connected = connected.contains(&info.slug);
            out.push(AppIntegration {
                slug: info.slug,
                name,
                description,
                logo_url: info.logo_url,
                connected: is_connected,
                configured: true,
                kind: AppKind::Composio {},
                tool_count: None,
            });
        }

        Ok(out)
    }

    /// Every tool of a Composio toolkit, for permissions UI and saving rules.
    pub(crate) async fn composio_toolkit_tools(
        &self,
        slug: &str,
    ) -> Result<Vec<ServerTool>, ApiError> {
        self.fetch_composio_toolkit_tools(slug, false).await
    }

    /// Re-fetches a Composio toolkit's tools, bypassing the cache TTL.
    pub(crate) async fn refresh_composio_toolkit_tools(
        &self,
        slug: &str,
    ) -> Result<Vec<ServerTool>, ApiError> {
        self.fetch_composio_toolkit_tools(slug, true).await
    }

    async fn fetch_composio_toolkit_tools(
        &self,
        slug: &str,
        force: bool,
    ) -> Result<Vec<ServerTool>, ApiError> {
        if !valid_slug(slug) {
            return Err(ApiError::NotFound {});
        }

        let Some(composio) = self.composio_instance().await else {
            return Err(ApiError::NotFound {});
        };
        let defs = if force {
            composio.refresh_toolkit_tools(slug).await
        } else {
            composio.toolkit_tools(slug).await
        }
        .map_err(internal("list toolkit tools"))?;

        if defs.is_empty() {
            return Err(ApiError::NotFound {});
        }

        Ok(defs
            .into_iter()
            .map(|def| ServerTool {
                name: def.display_name.unwrap_or_else(|| def.slug.clone()),
                slug: ToolSlug::new(&def.slug),
                hint: tool_hint(&def.tags),
            })
            .collect())
    }

    /// A link that connects a Composio app to the user.
    pub async fn connect_app(&self, slug: &str) -> Result<ConnectLink, ApiError> {
        let client = self.composio_app(slug).await?;
        let url = connect_url(
            &client,
            self.external_id(),
            slug,
            self.composio_callback_url.as_deref(),
        )
        .await
        .map_err(internal("start OAuth"))?;
        Ok(ConnectLink { url })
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

    /// The connected accounts of a multi-account app (Fastmail or Telegram), the default first.
    pub async fn app_accounts(&self, slug: &str) -> Result<Vec<AppAccount>, ApiError> {
        if slug == telegram::TELEGRAM {
            let accounts = self
                .telegram_accounts()
                .await
                .map_err(internal("list Telegram accounts"))?;
            return Ok(accounts
                .into_iter()
                .map(|account| AppAccount {
                    id: account.name,
                    address: account.label,
                })
                .collect());
        }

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

    /// Disconnects one account of a multi-account app (Fastmail or Telegram).
    pub async fn remove_app_account(&self, slug: &str, id: &str) -> Result<(), ApiError> {
        if slug == telegram::TELEGRAM {
            return self.remove_telegram_account(id).await;
        }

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

        if catalog_app(slug).is_some_and(|app| app.kind == (AppKind::Telegram {})) {
            let removed = self
                .remove_telegram()
                .await
                .map_err(internal("remove Telegram accounts"))?;
            return if removed {
                Ok(())
            } else {
                Err(ApiError::NotFound {})
            };
        }

        let user = self.external_id();
        let client = self.composio_app(slug).await?;
        let accounts = client
            .list_connected_accounts_for_user(Some(slug), Some(user))
            .await
            .map_err(internal("list connected accounts"))?;
        let ids: Vec<String> = accounts
            .into_iter()
            .filter(|account| account.user_id.as_deref().is_none_or(|id| id == user))
            .filter(|account| account.toolkit_slug().is_none_or(|s| s == slug))
            .map(|account| account.id)
            .collect();
        if ids.is_empty() {
            return Err(ApiError::NotFound {});
        }

        for id in ids {
            client
                .delete_connected_account(&id)
                .await
                .map_err(internal("delete connected account"))?;
        }

        Ok(())
    }

    /// The client for a Composio app the user may connect or disconnect.
    async fn composio_app(&self, slug: &str) -> Result<Arc<ComposioClient>, ApiError> {
        if slug == "fastmail" {
            return Err(ApiError::bad_request(
                "Fastmail connects through StartAppAuth with a localhost redirect.",
            ));
        }

        if slug == telegram::TELEGRAM {
            return Err(ApiError::bad_request(
                "Telegram connects through Settings > Apps with your phone number and login code.",
            ));
        }

        if !valid_slug(slug) {
            return Err(ApiError::bad_request("unknown app"));
        }

        self.composio_client().await.ok_or_else(|| {
            ApiError::bad_request("Composio is not configured yet. Add your Composio API key under Settings > Apps > Integrations.")
        })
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
