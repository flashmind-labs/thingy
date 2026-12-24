//! The Composio client: toolkits, connected accounts and logos.

use super::{
    CATALOG, catalog_app, custom_mcp,
    permissions::{self, ServerHint},
};
use crate::{
    AsyncMutex,
    protocol::{ApiError, AppKind},
};
use anyhow::{Context, Result, bail};
use flashmind::tools::composio::{
    ComposioClient, ComposioToolDef, ConnectedAccountInfo, SessionToolkits,
};
use futures::future::join_all;
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

pub(super) const COMPOSIO_URL: &str = "https://backend.composio.dev/api/v3.1";

pub(super) const LOGO_TTL: Duration = Duration::from_secs(60 * 60);

const TOOLKIT_TOOLS_TTL: Duration = Duration::from_secs(24 * 60 * 60);

pub(super) const METADATA_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) const TOOLS_TIMEOUT: Duration = Duration::from_secs(15);

/// Tools asked for per page, the most Composio gives; every page is read.
const TOOLS_PAGE: usize = 1000;

/// Connection states Composio reports for accounts that are not usable.
pub(super) const DEAD_STATES: &[&str] = &["EXPIRED", "REVOKED", "FAILED", "DELETED", "INACTIVE"];

/// Whether `slug` is a valid Composio toolkit slug (excluding built-in special slugs).
pub(crate) fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 64
        && slug != "fastmail"
        && slug != permissions::MAC_APP
        && !slug.starts_with(custom_mcp::PREFIX)
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Maps a dynamic Composio tool's tags to a permission hint.
/// Only tools explicitly marked `readOnlyHint` (with no acting tags) run without asking.
pub(crate) fn tool_hint(tags: &[String]) -> Option<ServerHint> {
    if tags.iter().any(|t| t == "destructiveHint") {
        return Some(ServerHint::Destructive);
    }

    let reads = tags.iter().any(|t| t == "readOnlyHint");
    let acts = tags
        .iter()
        .any(|t| matches!(t.as_str(), "createHint" | "updateHint" | "destructiveHint"));

    if reads && !acts {
        Some(ServerHint::ReadOnly)
    } else {
        None
    }
}

/// Metadata for a Composio toolkit from `/toolkits` or `/toolkits/{slug}`.
#[derive(Clone, Debug)]
pub(crate) struct ToolkitInfo {
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) logo_url: Option<String>,
}

fn short_description(raw: Option<&str>) -> String {
    let text = raw.unwrap_or("").trim();

    if text.is_empty() {
        return String::new();
    }

    let first = text
        .split_once(". ")
        .map_or(text, |(head, _)| head)
        .trim_end_matches('.');

    if first.chars().count() <= 120 {
        return first.to_owned();
    }

    let mut cut: String = first.chars().take(119).collect();
    if let Some(space) = cut.rfind(' ')
        && space > 40
    {
        cut.truncate(space);
    }
    cut.push('…');
    cut
}

/// Composio credentials from the server config.
pub struct ComposioSettings {
    pub key: SecretString,
    /// Where Composio sends the browser after OAuth, with `status` and `connected_account_id` appended.
    pub callback_url: Option<String>,
}

pub(crate) struct LogoCache {
    pub(super) fetched: Instant,
    pub(super) logos: HashMap<String, String>,
}

/// Toolkit metadata from `GET /toolkits/{slug}` or an item of `GET /toolkits`.
#[derive(Deserialize)]
pub(super) struct ToolkitDetails {
    #[serde(default)]
    pub(super) slug: String,
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) no_auth: bool,
    #[serde(default)]
    pub(super) composio_managed_auth_schemes: Vec<String>,
    #[serde(default)]
    pub(super) meta: Option<ToolkitMeta>,
}

#[derive(Deserialize)]
pub(super) struct ToolkitMeta {
    #[serde(default)]
    pub(super) logo: Option<String>,
    #[serde(default)]
    pub(super) description: Option<String>,
}

#[derive(Deserialize)]
struct ToolkitList {
    #[serde(default)]
    items: Vec<ToolkitDetails>,
}

impl ToolkitDetails {
    fn into_info(self, fallback_slug: &str) -> ToolkitInfo {
        let slug = if self.slug.is_empty() {
            fallback_slug.to_owned()
        } else {
            self.slug
        };
        let name = self
            .name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| permissions::capitalize(&slug.replace(['_', '-'], " ")));
        let description = short_description(
            self.meta
                .as_ref()
                .and_then(|meta| meta.description.as_deref()),
        );
        let logo_url = self
            .meta
            .and_then(|meta| meta.logo)
            .filter(|logo| logo.starts_with("https://"));
        ToolkitInfo {
            slug,
            name,
            description,
            logo_url,
        }
    }
}

/// A page of `GET /tools`.
#[derive(Deserialize)]
pub(super) struct ToolList {
    #[serde(default)]
    pub(super) items: Vec<ToolItem>,
    #[serde(default)]
    pub(super) next_cursor: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct ToolItem {
    pub(super) slug: String,
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) description: Option<String>,
    #[serde(default)]
    pub(super) input_parameters: Value,
    #[serde(default)]
    pub(super) toolkit: Option<ToolkitRef>,
    #[serde(default)]
    pub(super) tags: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct ToolkitRef {
    pub(super) slug: String,
}

impl From<ToolItem> for ComposioToolDef {
    fn from(item: ToolItem) -> Self {
        Self {
            slug: item.slug,
            display_name: item.name,
            description: item.description,
            input_schema: item.input_parameters,
            toolkit_slug: item.toolkit.map(|toolkit| toolkit.slug),
            tags: item.tags,
        }
    }
}

/// The Composio account every user shares, with its metadata and tool caches.
pub struct Composio {
    /// Where its API is.
    pub(super) url: String,
    pub(crate) settings: ComposioSettings,
    pub(crate) http: reqwest::Client,
    pub(crate) logos: AsyncMutex<Option<LogoCache>>,
    toolkits: AsyncMutex<HashMap<String, (Instant, ToolkitInfo)>>,
    toolkit_tools: AsyncMutex<HashMap<String, (Instant, Vec<ComposioToolDef>)>>,
}

impl Composio {
    pub fn new(settings: ComposioSettings) -> Self {
        Self {
            url: COMPOSIO_URL.to_owned(),
            settings,
            // Panics only as `Client::new` would.
            http: thingy_proto::https::client()
                .build()
                .expect("an HTTPS client"),
            logos: AsyncMutex::new(None),
            toolkits: AsyncMutex::new(HashMap::new()),
            toolkit_tools: AsyncMutex::new(HashMap::new()),
        }
    }

    /// Logo URLs by slug, refreshed at most hourly; failures leave logos out.
    pub(crate) async fn logos(&self) -> HashMap<String, String> {
        let mut cache = self.logos.lock().await;

        if let Some(cached) = cache.as_ref().filter(|c| c.fetched.elapsed() < LOGO_TTL) {
            return cached.logos.clone();
        }

        let slugs = CATALOG
            .iter()
            .filter(|app| app.kind == (AppKind::Composio {}))
            .map(|app| app.slug);
        let fetched = join_all(slugs.map(|slug| async move {
            let logo = self.fetch_logo(slug).await;
            (slug, logo)
        }))
        .await;
        let mut logos = HashMap::new();
        let mut failures = 0;

        for (slug, logo) in fetched {
            match logo {
                Ok(Some(url)) => {
                    logos.insert(slug.to_owned(), url);
                }
                Ok(None) => {}
                Err(error) => {
                    failures += 1;
                    log::debug!("toolkit metadata failed; slug={slug} error={error:#}");
                }
            }
        }

        if failures > 0 {
            log::warn!("toolkit metadata unavailable for {failures} apps");
        }
        // Keep a partial result only until the next request, so a brief outage
        // does not hide logos for an hour.
        if failures == 0 {
            *cache = Some(LogoCache {
                fetched: Instant::now(),
                logos: logos.clone(),
            });
        }

        logos
    }

    /// The definitions of the Composio tools named in `slugs`, in one request.
    pub(crate) async fn tools(&self, slugs: &[&str]) -> Result<Vec<ComposioToolDef>> {
        if slugs.is_empty() {
            return Ok(Vec::new());
        }

        let response = self
            .http
            .get(format!("{}/tools", self.url))
            .header("x-api-key", self.settings.key.expose_secret())
            .query(&[
                ("tool_slugs", slugs.join(",")),
                ("limit", slugs.len().to_string()),
            ])
            .timeout(TOOLS_TIMEOUT)
            .send()
            .await
            .context("request failed")?;
        let status = response.status();

        if !status.is_success() {
            bail!("Composio returned {status}");
        }

        let page: ToolList = response.json().await.context("invalid tool list")?;
        Ok(page.items.into_iter().map(ComposioToolDef::from).collect())
    }

    /// Checks whether this API key is accepted by Composio (`Ok(false)` on 401/403).
    pub(crate) async fn verify_key(&self) -> Result<bool> {
        let response = self
            .http
            .get(format!("{}/toolkits", self.url))
            .header("x-api-key", self.settings.key.expose_secret())
            .query(&[("limit", "1")])
            .timeout(METADATA_TIMEOUT)
            .send()
            .await
            .context("request failed")?;
        let status = response.status();

        if status.is_success() {
            return Ok(true);
        }

        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Ok(false);
        }

        bail!("Composio returned {status}");
    }

    /// Fetches and caches metadata for a single Composio toolkit.
    pub(crate) async fn toolkit_info(&self, slug: &str) -> Result<Option<ToolkitInfo>> {
        if !valid_slug(slug) {
            return Ok(None);
        }

        if let Some(info) = self
            .toolkits
            .lock()
            .await
            .get(slug)
            .filter(|(at, _)| at.elapsed() < LOGO_TTL)
            .map(|(_, info)| info.clone())
        {
            return Ok(Some(info));
        }

        let response = self
            .http
            .get(format!("{}/toolkits/{slug}", self.url))
            .header("x-api-key", self.settings.key.expose_secret())
            .timeout(METADATA_TIMEOUT)
            .send()
            .await
            .context("request failed")?;
        let status = response.status();

        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }

        if !status.is_success() {
            bail!("Composio returned {status}");
        }

        let details: ToolkitDetails = response.json().await.context("invalid toolkit")?;
        let info = details.into_info(slug);
        self.toolkits
            .lock()
            .await
            .insert(slug.to_owned(), (Instant::now(), info.clone()));
        Ok(Some(info))
    }

    /// Fetches cached or fresh metadata for each slug in parallel; failures are skipped.
    pub(crate) async fn toolkits_for(&self, slugs: &[String]) -> HashMap<String, ToolkitInfo> {
        let fetched = join_all(slugs.iter().map(|slug| async move {
            let result = self.toolkit_info(slug).await;
            (slug.as_str(), result)
        }))
        .await;
        let mut out = HashMap::new();

        for (slug, result) in fetched {
            match result {
                Ok(Some(info)) => {
                    out.insert(slug.to_owned(), info);
                }
                Ok(None) => {}
                Err(error) => {
                    log::debug!("toolkit metadata failed; slug={slug} error={error:#}");
                }
            }
        }

        out
    }

    /// Searches Composio-managed OAuth toolkits (or popular ones when `query` is empty).
    pub(crate) async fn search_toolkits(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<ToolkitInfo>> {
        let fetch_limit = (limit * 2).clamp(20, 80);
        let mut params = vec![
            ("managed_by", "composio".to_owned()),
            ("sort_by", "usage".to_owned()),
            ("limit", fetch_limit.to_string()),
        ];
        let trimmed = query.trim();

        if !trimmed.is_empty() {
            params.push(("search", trimmed.to_owned()));
        }

        let response = self
            .http
            .get(format!("{}/toolkits", self.url))
            .header("x-api-key", self.settings.key.expose_secret())
            .query(&params)
            .timeout(TOOLS_TIMEOUT)
            .send()
            .await
            .context("request failed")?;
        let status = response.status();

        if !status.is_success() {
            bail!("Composio returned {status}");
        }

        let page: ToolkitList = response.json().await.context("invalid toolkit list")?;
        let mut out = Vec::with_capacity(limit);
        let now = Instant::now();
        let mut cache = self.toolkits.lock().await;

        for item in page.items {
            if item.no_auth
                || item.composio_managed_auth_schemes.is_empty()
                || !valid_slug(&item.slug)
            {
                continue;
            }

            let info = item.into_info("");
            cache.insert(info.slug.clone(), (now, info.clone()));
            out.push(info);

            if out.len() >= limit {
                break;
            }
        }

        Ok(out)
    }

    /// Every current tool of a toolkit, cached for [`TOOLKIT_TOOLS_TTL`]. When Composio fails, the
    /// last list it gave, or for a catalog app the tools the catalog names.
    pub(crate) async fn toolkit_tools(&self, slug: &str) -> Result<Vec<ComposioToolDef>> {
        self.fetch_and_cache_toolkit_tools(slug, false).await
    }

    /// Re-fetches a toolkit's tools from Composio, bypassing the cache TTL.
    pub(crate) async fn refresh_toolkit_tools(&self, slug: &str) -> Result<Vec<ComposioToolDef>> {
        self.fetch_and_cache_toolkit_tools(slug, true).await
    }

    async fn fetch_and_cache_toolkit_tools(
        &self,
        slug: &str,
        force: bool,
    ) -> Result<Vec<ComposioToolDef>> {
        if !valid_slug(slug) {
            return Ok(Vec::new());
        }

        let cached = self.toolkit_tools.lock().await.get(slug).cloned();

        if !force
            && let Some((at, defs)) = &cached
            && at.elapsed() < TOOLKIT_TOOLS_TTL
        {
            return Ok(defs.clone());
        }

        let picked: Vec<&str> = catalog_app(slug)
            .map(|app| app.tools.iter().map(|tool| tool.slug).collect())
            .unwrap_or_default();
        let mut defs = match self.fetch_toolkit_tools(slug).await {
            Ok(defs) => defs,
            Err(error) => {
                log::warn!("apps: unable to list every {slug} tool: {error:#}");

                if let Some((_, defs)) = cached {
                    return Ok(defs);
                }

                if picked.is_empty() {
                    return Err(error);
                }

                return self.tools(&picked).await;
            }
        };

        // Triggers, feeds and prompts count on the catalog's tools, so one the list leaves
        // out is read by name.
        let missing: Vec<&str> = picked
            .into_iter()
            .filter(|slug| !defs.iter().any(|def| def.slug == *slug))
            .collect();

        match self.tools(&missing).await {
            Ok(found) => defs.extend(found),
            Err(error) => log::warn!("apps: unable to read {missing:?}: {error:#}"),
        }

        permissions::register_dynamic_tools(slug, defs.iter().map(|def| def.slug.as_str()));
        self.toolkit_tools
            .lock()
            .await
            .insert(slug.to_owned(), (Instant::now(), defs.clone()));
        Ok(defs)
    }

    /// Reads every page of a toolkit's tools, leaving out deprecated ones.
    async fn fetch_toolkit_tools(&self, slug: &str) -> Result<Vec<ComposioToolDef>> {
        let mut defs = Vec::new();
        let mut cursor: Option<String> = None;

        loop {
            let mut query = vec![
                ("toolkit_slug", slug.to_owned()),
                ("limit", TOOLS_PAGE.to_string()),
            ];
            query.extend(cursor.clone().map(|cursor| ("cursor", cursor)));

            let response = self
                .http
                .get(format!("{}/tools", self.url))
                .header("x-api-key", self.settings.key.expose_secret())
                .query(&query)
                .timeout(TOOLS_TIMEOUT)
                .send()
                .await
                .context("request failed")?;
            let status = response.status();

            if !status.is_success() {
                bail!("Composio returned {status}");
            }

            let page: ToolList = response.json().await.context("invalid tool list")?;
            defs.extend(
                page.items
                    .into_iter()
                    .filter(|item| !item.tags.iter().any(|tag| tag == "deprecated"))
                    .map(ComposioToolDef::from),
            );
            let next = page.next_cursor.filter(|next| !next.is_empty());

            if next.is_none() {
                return Ok(defs);
            }

            if next == cursor {
                bail!("Composio repeated a page of tools");
            }

            cursor = next;
        }
    }

    pub(super) async fn fetch_logo(&self, slug: &str) -> Result<Option<String>> {
        Ok(self
            .toolkit_info(slug)
            .await?
            .and_then(|info| info.logo_url))
    }
}

/// Checks that `slug` is an app connected over MCP OAuth.
pub(crate) fn mcp_app(slug: &str) -> Result<(), ApiError> {
    match catalog_app(slug) {
        Some(app) if app.kind == (AppKind::Fastmail {}) => Ok(()),
        Some(_) => Err(ApiError::bad_request(
            "This app connects through ConnectApp.",
        )),
        None => Err(ApiError::bad_request("unknown app")),
    }
}

/// Slugs of the toolkits `user` has a usable account for.
pub(crate) async fn connected_slugs(
    client: &ComposioClient,
    user: &str,
) -> Result<HashSet<String>> {
    Ok(connected_accounts(client, user)
        .await?
        .iter()
        .filter_map(|account| account.toolkit_slug().map(str::to_owned))
        .collect())
}

/// The usable Composio accounts of `user`.
pub(crate) async fn connected_accounts(
    client: &ComposioClient,
    user: &str,
) -> Result<Vec<ConnectedAccountInfo>> {
    let accounts = client
        .list_connected_accounts_for_user(None, Some(user))
        .await?;
    Ok(accounts
        .into_iter()
        .filter(|account| account.user_id.as_deref().is_none_or(|id| id == user))
        .filter(|account| {
            account
                .status
                .as_deref()
                .is_none_or(|status| !DEAD_STATES.contains(&status.to_ascii_uppercase().as_str()))
        })
        .collect())
}

/// An OAuth URL for `slug`, via a Tool Router session scoped to the toolkit.
pub(crate) async fn connect_url(
    client: &ComposioClient,
    user: &str,
    slug: &str,
    callback: Option<&str>,
) -> Result<String> {
    let auth_config = client
        .list_auth_configs(Some(slug))
        .await?
        .into_iter()
        .next()
        .map(|config| HashMap::from([(slug.to_owned(), config.id)]));
    let toolkits = SessionToolkits {
        enable: Some(vec![slug.to_owned()]),
        disable: None,
    };
    let session = client
        .create_session(user, Some(toolkits), callback, auth_config)
        .await?;
    match client
        .session_link(&session.session_id, slug, callback)
        .await
    {
        Ok(link) => Ok(link.redirect_url),
        Err(error) => match session.connection_urls.get(slug) {
            Some(url) => Ok(url.clone()),
            None => Err(error),
        },
    }
}

/// Logs a provider failure and hides it from the client.
pub(crate) fn internal(what: &'static str) -> impl Fn(anyhow::Error) -> ApiError {
    move |error| {
        log::warn!("apps: unable to {what}: {error:#}");
        ApiError::Internal {}
    }
}

#[cfg(test)]
#[path = "../tests/apps_composio.rs"]
mod tests;
