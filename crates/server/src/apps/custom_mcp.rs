//! Remote MCP servers the user adds by URL.
//! Calls are rate limited per host and per user, and the URL may be any http or https address.

pub(crate) mod direct;
pub(crate) mod hosted;
pub(crate) mod icon;
pub(crate) mod transport;
mod url;

pub(crate) use direct::{Direct, Networks, Offered, Proxy, SecretOwner, Target};
pub(crate) use transport::{Auth, SavedProxy, Transport};
pub(crate) use url::{UrlError, check_url, host_of};

use crate::{
    account::user::User,
    app::desktop::Desktops,
    apps::{
        kept,
        mcp::lost_login,
        permissions::{ServerHint, ServerHints, ServerTool, ToolSlug},
        rayfish::RayfishError,
        shelf::Group,
        tailscale::TailscaleError,
    },
    lock,
    protocol::{
        McpAuthInfo, McpProcess, McpServer as McpServerInfo, McpTool, McpTools, McpTransportInfo,
        desktop::LocalMcpServer,
    },
    store::{CustomMcp, McpServerRow},
};
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use flashmind::{
    tools::mcp::{McpConfigProvider, McpRegistry, McpServerConfig, McpToolCallResult, McpToolDef},
    types::tool::{Tool, ToolContext, ToolResult},
};
use reqwest::{ClientBuilder, StatusCode, Url, header::HeaderMap};
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, LazyLock, Mutex, Weak},
    time::{Duration, Instant},
};
use tokio::time::{Instant as TokioInstant, sleep_until};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Requirement {
    service: String,
    address: std::net::SocketAddr,
}

fn setting(kind: &str, server: &str) -> String {
    format!(
        "THINGY_{kind}_{}",
        server.replace('-', "_").to_ascii_uppercase()
    )
}

pub(crate) fn proxy_key(server: &str) -> Option<String> {
    let key = setting("PROXY", server);
    std::env::var_os(&key).map(|_| key)
}

pub(crate) async fn check_requirement(server: &str) -> Result<(), String> {
    let key = setting("REQUIRES", server);
    let Some(value) = std::env::var_os(&key) else {
        return Ok(());
    };

    let requirement = value
        .to_str()
        .and_then(|raw| serde_json::from_str::<Requirement>(raw).ok())
        .filter(|rule| !rule.service.trim().is_empty() && rule.address.port() != 0)
        .ok_or_else(|| {
            format!("Check {key} on the server. Give a service name and TCP address.")
        })?;

    requirement.check().await
}

impl Requirement {
    async fn check(&self) -> Result<(), String> {
        let probe = tokio::net::TcpStream::connect(self.address);

        match tokio::time::timeout(Duration::from_secs(2), probe).await {
            Ok(Ok(_)) => Ok(()),
            _ => Err(format!(
                "This MCP server requires {}. Check that it is running and reachable from the Thingy server before retrying.",
                self.service
            )),
        }
    }
}

/// Prefix of every added server's row name and tool name, so "gmail" cannot pose as Gmail.
pub(crate) const PREFIX: &str = "mcp_";
/// What the names of added servers' tools start with; Thingy's own `mcp_` tools are lower case.
pub(crate) const TOOL_PREFIX: &str = "MCP_";
/// Longest part of a row name after `PREFIX`.
const MAX_SLUG: usize = 16;
/// Longest name a model provider takes for a tool.
const MAX_TOOL_NAME: usize = 64;
/// Longest tool description and schema the model gets; longer ones are shortened.
const MAX_DESCRIPTION: usize = 1000;
const MAX_SCHEMA_BYTES: usize = 8 * 1024;
/// Longest description of one field in a schema being shortened, in characters.
const SHORT_PROSE: usize = 120;
/// Levels of fields a schema keeps once cutting its prose is not enough.
const SHALLOW_DEPTH: usize = 4;
/// Longest result a custom tool hands the model.
pub(crate) const MAX_OUTPUT_BYTES: usize = 32 * 1024;
/// Longest name and URL a user may give.
pub(crate) const MAX_LABEL: usize = 60;
pub(crate) const MAX_URL: usize = 2000;
/// How long a host that said it is overloaded is left alone.
const PAUSE_ON_LIMIT: Duration = Duration::from_secs(60);
/// Failures in a row that make a host rest, and for how long.
const FAILURES_TO_REST: u32 = 5;
const REST: Duration = Duration::from_secs(5 * 60);
/// How long a host's addresses count as checked.
const RECHECK_AFTER: Duration = Duration::from_secs(5 * 60);
/// How long a connection stays open after its last call.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// How long the check of a token a server may have refused waits.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Shared by every user, since the limit is the host's.
pub(crate) static LIMITS: LazyLock<Limits> = LazyLock::new(Limits::default);

/// `mcp_` plus the lowercased label with non-alphanumerics as `-` (no `_`, so tool names split back).
pub(crate) fn server_name(label: &str) -> Option<String> {
    let mut slug = String::new();

    for c in label.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= MAX_SLUG {
            break;
        }
    }

    let slug = slug.trim_end_matches('-');
    (!slug.is_empty()).then(|| format!("{PREFIX}{slug}"))
}

/// Whether `name` is a row name of a server the user added.
pub(crate) fn is_custom(name: &str) -> bool {
    name.starts_with(PREFIX)
}

/// A call that was not made: the host is resting after saying it was overloaded or failing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Paused;

impl Paused {
    fn message(self, server: &str) -> String {
        format!(
            "{server} is limiting requests right now. Tell the user to try again in a few minutes."
        )
    }
}

/// How a call went, for the host's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Ok,
    /// The host answered 429 or 503, or said so in its result.
    Limited,
    Failed,
}

#[derive(Default)]
struct HostState {
    paused_until: Option<Instant>,
    failures: u32,
    checked_at: Option<Instant>,
}

/// Which hosts are resting. Thingy sets no limit of its own on calls.
#[derive(Default)]
pub(crate) struct Limits {
    hosts: Mutex<HashMap<String, HostState>>,
}

/// A call under way.
pub(crate) struct Permit<'a> {
    limits: &'a Limits,
    host: String,
}

impl Permit<'_> {
    /// Records how the call went.
    pub(crate) fn finish(self, outcome: Outcome) {
        self.limits.record(&self.host, outcome, Instant::now());
    }
}

impl Limits {
    /// Lets a call to `host` go unless the host is resting.
    pub(crate) fn begin(&self, host: &str) -> Result<Permit<'_>, Paused> {
        self.begin_at(host, Instant::now())
    }

    fn begin_at(&self, host: &str, now: Instant) -> Result<Permit<'_>, Paused> {
        let resting = self.hosts.lock().is_ok_and(|hosts| {
            hosts
                .get(host)
                .and_then(|state| state.paused_until)
                .is_some_and(|until| now < until)
        });

        if resting {
            return Err(Paused);
        }

        Ok(Permit {
            limits: self,
            host: host.to_owned(),
        })
    }

    fn record(&self, host: &str, outcome: Outcome, now: Instant) {
        let Ok(mut hosts) = self.hosts.lock() else {
            return;
        };
        let state = hosts.entry(host.to_owned()).or_default();

        match outcome {
            Outcome::Ok => state.failures = 0,
            Outcome::Limited => {
                log::warn!("mcp: {host} is limiting requests, pausing it");
                state.paused_until = Some(now + PAUSE_ON_LIMIT);
            }
            Outcome::Failed => {
                state.failures += 1;

                if state.failures >= FAILURES_TO_REST {
                    log::warn!(
                        "mcp: {host} failed {} times in a row, resting it",
                        state.failures
                    );
                    state.paused_until = Some(now + REST);
                    state.failures = 0;
                }
            }
        }
    }

    /// Whether `host` needs its addresses checked again.
    fn needs_check(&self, host: &str, now: Instant) -> bool {
        self.hosts.lock().map_or(true, |hosts| {
            hosts
                .get(host)
                .and_then(|state| state.checked_at)
                .is_none_or(|at| now.duration_since(at) >= RECHECK_AFTER)
        })
    }

    fn mark_checked(&self, host: &str, now: Instant) {
        if let Ok(mut hosts) = self.hosts.lock() {
            hosts.entry(host.to_owned()).or_default().checked_at = Some(now);
        }
    }
}

/// Checks `url` again when its host was not checked lately.
pub(crate) async fn recheck(url: &str) -> Result<(), UrlError> {
    let host = host_of(url);
    let now = Instant::now();

    if !LIMITS.needs_check(&host, now) {
        return Ok(());
    }

    check_url(url).await?;
    LIMITS.mark_checked(&host, now);
    Ok(())
}

/// How an error from a call reads for the host's state.
pub(crate) fn outcome_of(error: &anyhow::Error) -> Outcome {
    let text = format!("{error:#}").to_ascii_lowercase();
    if limited_text(&text) {
        Outcome::Limited
    } else {
        Outcome::Failed
    }
}

fn limited_text(text: &str) -> bool {
    text.contains("429")
        || text.contains("too many requests")
        || text.contains("rate limit")
        || text.contains("503")
        || text.contains("service unavailable")
}

/// Whether a call failed because the server has no such tool, such as one it renamed or dropped.
fn unknown_tool(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    text.contains("unknown tool")
        || text.contains("no such tool")
        || text.contains("method not found")
        || text.contains("-32601")
        || (text.contains("tool") && text.contains("not found"))
}

/// What to tell the model after reading a server's tools again, when the list changed: whether
/// `tool` is gone, and the tools the agent has from now on. `None` when the names are the same.
pub(crate) fn tools_changed(
    server: &str,
    label: &str,
    tool: &str,
    before: &[McpToolDef],
    after: &[McpToolDef],
    off: &[String],
) -> Option<String> {
    fn names(defs: &[McpToolDef]) -> HashSet<&str> {
        defs.iter().map(|def| def.name.as_str()).collect()
    }

    if names(before) == names(after) {
        return None;
    }

    let now: Vec<String> = enabled_names(server, after, off)
        .iter()
        .map(|name| tool_name(server, name))
        .collect();
    let now = if now.is_empty() {
        "none".to_owned()
    } else {
        now.join(", ")
    };
    let gone = if after.iter().any(|def| def.name == tool) {
        String::new()
    } else {
        format!("{label} no longer has the tool {tool}. ")
    };
    Some(format!(
        "{gone}The tool list of {label} changed, and Thingy read it again. Its tools from the \
         next message on: {now}."
    ))
}

/// What the app lists for an added server; `process` is a stdio server's.
pub(crate) fn info(
    name: &str,
    custom: &CustomMcp,
    connected: bool,
    tools: Vec<String>,
    process: Option<McpProcess>,
) -> McpServerInfo {
    let mut transport = custom.transport.info();

    // It asked for the sign-in itself, whatever it was added with.
    if custom.sign_in
        && let McpTransportInfo::Http { auth, .. } = &mut transport
        && *auth == McpAuthInfo::None
    {
        *auth = McpAuthInfo::OAuth;
    }

    if let McpTransportInfo::Http {
        proxy,
        rayfish,
        tailscale,
        ..
    } = &mut transport
        && proxy_key(name).is_some()
    {
        *rayfish = false;
        *tailscale = false;
        *proxy = Some("Managed by server".to_owned());
    }

    McpServerInfo {
        id: name.to_owned(),
        name: custom.label.clone(),
        url: custom.url.clone(),
        connected,
        sign_in: signs_in(custom),
        tools,
        icon_url: custom.icon_url.clone(),
        transport: Some(transport),
        process: matches!(custom.transport, Transport::Stdio(_) | Transport::Hosted(_))
            .then(|| process.unwrap_or(McpProcess::Stopped)),
    }
}

/// Whether the server is reached over HTTP, so its URL and host mean something.
pub(crate) fn is_http(custom: &CustomMcp) -> bool {
    matches!(custom.transport, Transport::Http { .. })
}

/// Where a server says how to sign in to it.
const PROTECTED_RESOURCE: &str = "/.well-known/oauth-protected-resource";
const METADATA_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_METADATA_BYTES: usize = 64 * 1024;

/// The part of that answer that says there is a sign-in.
#[derive(serde::Deserialize)]
struct ProtectedResource {
    #[serde(default)]
    authorization_servers: Vec<String>,
}

/// What an added server offered at its last connect.
pub(crate) fn offered(row: &McpServerRow) -> Offered {
    serde_json::from_value::<McpServerConfig>(row.config.clone())
        .map(|stored| Offered {
            tools: stored.cached_tools,
            instructions: stored.instructions,
        })
        .unwrap_or_default()
}

/// The registry config for an added server: URL and token from the row, tools and instructions
/// from its last connect. `CustomProvider::save_config` keeps only those, so the token is never
/// saved here.
pub(crate) fn config_of(row: &McpServerRow, custom: &CustomMcp) -> McpServerConfig {
    use secrecy::ExposeSecret;

    let Offered {
        tools,
        instructions,
    } = offered(row);

    McpServerConfig {
        name: row.name.clone(),
        url: Some(custom.url.clone()),
        bearer_token: custom
            .transport
            .bearer()
            .map(|token| token.expose_secret().to_owned()),
        cached_tools: tools,
        instructions,
        ..Default::default()
    }
}

/// Whether the server at `url` turns the credentials in `headers` down. A failed connect does
/// not say why, so this asks once more with a plain `initialize` and reads the status.
pub(crate) async fn refused(url: &str, auth: &Auth) -> bool {
    match auth.headers() {
        Ok(headers) if !headers.is_empty() => {
            let answer = status_at(reqwest::Client::builder(), url, headers).await;
            answer.is_some_and(is_refusal)
        }
        _ => false,
    }
}

pub(crate) fn is_refusal(status: StatusCode) -> bool {
    matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
}

/// What one of the user's private networks says is in the way, when that is why a server was not
/// reached. The server itself did nothing wrong then.
pub(crate) fn network_error(error: &anyhow::Error) -> Option<String> {
    let rayfish = error
        .downcast_ref::<RayfishError>()
        .map(ToString::to_string);
    rayfish.or_else(|| {
        error
            .downcast_ref::<TailscaleError>()
            .map(ToString::to_string)
    })
}

/// The status `url` answers a plain `initialize` with over the private network `over`, or why
/// nothing answered; `None` when `over` is not one. Like the connection itself, it never goes
/// around the network.
pub(crate) async fn status_over(
    over: &Proxy,
    url: &str,
    auth: &Auth,
) -> Option<Result<StatusCode, String>> {
    let client = reqwest::Client::builder();
    let headers = auth.headers().unwrap_or_default();

    match over {
        Proxy::Rayfish(rayfish) => {
            let proxy = rayfish.proxy().await.ok();
            let proxy = proxy.and_then(|now| direct::parse_proxy(now.url().expose_secret()).ok());
            let answer = match proxy {
                Some(proxy) => status_at(client.proxy(proxy), url, headers).await,
                None => None,
            };

            Some(match answer {
                Some(status) => Ok(status),
                None => Err(rayfish.no_answer(url).await),
            })
        }
        Proxy::Tailscale(tailscale) => {
            let answer = match tailscale.tunnel(url).await {
                Ok(tunnel) => status_at(direct::through(client, &tunnel), url, headers).await,
                Err(error) => return Some(Err(error.to_string())),
            };

            Some(match answer {
                Some(status) => Ok(status),
                None => Err(tailscale.no_answer(url).await.to_string()),
            })
        }
        Proxy::Environment(_) | Proxy::Saved(_) => None,
    }
}

async fn status_at(client: ClientBuilder, url: &str, headers: HeaderMap) -> Option<StatusCode> {
    let client = client.timeout(PROBE_TIMEOUT).build().ok()?;
    let initialize = json!({
        "jsonrpc": "2.0",
        "id": 0,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": {"name": "thingy", "version": env!("CARGO_PKG_VERSION")},
        },
    });
    let answer = client
        .post(url)
        .headers(headers)
        .header(
            reqwest::header::ACCEPT,
            "application/json, text/event-stream",
        )
        .json(&initialize)
        .send()
        .await;
    Some(answer.ok()?.status())
}

/// Whether the server signs in with OAuth, as it asked or as the user chose.
fn signs_in(custom: &CustomMcp) -> bool {
    custom.sign_in || matches!(custom.transport.auth(), Some(Auth::SignIn))
}

/// Whether the server at `url` says it has an OAuth sign-in (RFC 9728), though it answered
/// without one.
pub(crate) async fn offers_sign_in(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    let Ok(client) = reqwest::Client::builder().timeout(METADATA_TIMEOUT).build() else {
        return false;
    };
    let path = url.path().trim_end_matches('/');

    for place in [
        format!("{PROTECTED_RESOURCE}{path}"),
        PROTECTED_RESOURCE.to_owned(),
    ] {
        let Ok(place) = url.join(&place) else {
            continue;
        };
        let Ok(answer) = client.get(place).send().await else {
            return false;
        };

        if !answer.status().is_success() {
            continue;
        }

        let body = icon::read_capped(answer, MAX_METADATA_BYTES).await;

        if serde_json::from_str::<ProtectedResource>(&body)
            .is_ok_and(|resource| !resource.authorization_servers.is_empty())
        {
            return true;
        }
    }

    false
}

/// Whether the server needs no sign-in or the user signed in.
pub(crate) fn ready(row: &McpServerRow) -> bool {
    row.custom.as_ref().is_some_and(|custom| {
        !custom.transport.via_registry() || !signs_in(custom) || row.credentials.is_some()
    })
}

/// Stores added servers' tools and tokens; lists none, so the registry connects each lazily.
pub(crate) struct CustomProvider {
    pub(crate) user: Weak<User>,
}

impl CustomProvider {
    fn user(&self) -> Result<Arc<User>> {
        self.user.upgrade().ok_or_else(|| anyhow!("user is gone"))
    }
}

#[async_trait]
impl McpConfigProvider for CustomProvider {
    async fn list_configs(&self) -> Result<Vec<McpServerConfig>> {
        Ok(Vec::new())
    }

    /// Keeps only the cached tools and instructions; the URL lives in its own column.
    async fn save_config(&self, config: &McpServerConfig) -> Result<()> {
        if !is_custom(&config.name) {
            anyhow::bail!("not an added MCP server");
        }

        let kept = McpServerConfig {
            name: config.name.clone(),
            cached_tools: config.cached_tools.clone(),
            instructions: config.instructions.clone(),
            ..Default::default()
        };
        self.user()?
            .save_mcp_config(&config.name, serde_json::to_value(&kept)?)
            .await
    }

    /// The row goes only when the user removes the server.
    async fn delete_config(&self, _name: &str) -> Result<()> {
        Ok(())
    }

    async fn save_credentials(&self, name: &str, credentials: &Value) -> Result<()> {
        self.user()?
            .save_mcp_credentials(name, credentials.clone())
            .await
    }

    async fn load_credentials(&self, name: &str) -> Result<Option<Value>> {
        self.user()?.mcp_credentials(name).await
    }
}

/// Registers `config` with `registry` unless it already is.
pub(crate) async fn register(registry: &McpRegistry, config: &McpServerConfig) -> Result<()> {
    if registry.get_config(&config.name).await.is_none() {
        registry.add(config.clone()).await?;
    }

    Ok(())
}

/// The users whose registry has a reap waiting.
static REAPS: LazyLock<Reaps> = LazyLock::new(Reaps::default);

/// Last call time of each user with a reap waiting, so each user has at most one reap task.
#[derive(Default)]
struct Reaps {
    last_call: Mutex<HashMap<String, TokioInstant>>,
}

impl Reaps {
    /// Notes a call; true when no reap waits yet.
    fn called(&self, user: &str, now: TokioInstant) -> bool {
        lock(&self.last_call).insert(user.to_owned(), now).is_none()
    }

    /// When `user`'s reap is due, or `None` once it is due at `now`.
    fn due(&self, user: &str, now: TokioInstant) -> Option<TokioInstant> {
        let mut calls = lock(&self.last_call);
        let at = *calls.get(user)? + IDLE;

        if at <= now {
            calls.remove(user);
            return None;
        }

        Some(at)
    }
}

/// Closes `user`'s idle registry connections after `IDLE`, one waiting task per user. `Direct`
/// closes its own.
fn reap_later(registry: &McpRegistry, user: &str) {
    if !REAPS.called(user, TokioInstant::now()) {
        return;
    }

    let registry = registry.clone();
    let user = user.to_owned();
    tokio::spawn(async move {
        while let Some(at) = REAPS.due(&user, TokioInstant::now()) {
            sleep_until(at).await;
        }

        registry.reap_idle(IDLE).await;
    });
}

/// How the agent's tools reach an added server, beyond the registry.
#[derive(Clone)]
pub(crate) struct Ways {
    pub(crate) registry: McpRegistry,
    pub(crate) direct: Arc<Direct>,
    /// The users' Macs, for servers that run on one.
    pub(crate) desktops: Arc<Desktops>,
    pub(crate) networks: Networks,
}

/// The agent's name for `tool` of server `name`, such as `MCP_MY-NOTES_SEARCH_PAGES`.
pub(crate) fn tool_name(name: &str, tool: &str) -> String {
    let mut out = name.to_ascii_uppercase();
    out.push('_');

    for c in tool.chars() {
        if out.len() >= MAX_TOOL_NAME {
            break;
        }

        out.push(if c.is_ascii_alphanumeric() {
            c.to_ascii_uppercase()
        } else {
            '_'
        });
    }

    out
}

/// `schema` in at most `MAX_SCHEMA_BYTES`, so a tool with a large one is kept. It loses the
/// least it can: long prose first, then all prose, then nested fields, then optional ones.
pub(crate) fn fitted(schema: &Value) -> Value {
    if fits(schema) {
        return schema.clone();
    }

    let mut short = schema.clone();

    for prose in [SHORT_PROSE, 0] {
        cut_prose(&mut short, prose);

        if fits(&short) {
            return short;
        }
    }

    for depth in (1..=SHALLOW_DEPTH).rev() {
        let mut shallow = outline(schema, depth);
        note_shortened(&mut shallow);

        if fits(&shallow) {
            return shallow;
        }
    }

    let mut required = outline(schema, 1);
    keep_required(&mut required);
    note_shortened(&mut required);

    if fits(&required) {
        return required;
    }

    let mut open = json!({"type": "object"});
    note_shortened(&mut open);
    open
}

fn fits(schema: &Value) -> bool {
    serde_json::to_vec(schema).is_ok_and(|bytes| bytes.len() <= MAX_SCHEMA_BYTES)
}

/// Tells the model that fields are missing from `schema`.
fn note_shortened(schema: &mut Value) {
    schema["description"] = json!(
        "Shortened: some fields are not described here. The server checks the arguments and \
         says what is wrong."
    );
}

/// Drops the parts of `schema` that only explain it, and cuts descriptions to `most` characters.
fn cut_prose(schema: &mut Value, most: usize) {
    let Value::Object(fields) = schema else {
        return;
    };

    for key in [
        "title",
        "examples",
        "example",
        "$comment",
        "markdownDescription",
    ] {
        fields.remove(key);
    }

    if let Some(Value::String(text)) = fields.get_mut("description") {
        *text = text.chars().take(most).collect();

        if text.is_empty() {
            fields.remove("description");
        }
    }

    for (key, value) in fields.iter_mut() {
        match (key.as_str(), value) {
            // The keys of these are names the server chose, not schema words.
            (
                "properties" | "patternProperties" | "$defs" | "definitions" | "dependentSchemas",
                Value::Object(named),
            ) => named.values_mut().for_each(|value| cut_prose(value, most)),
            ("anyOf" | "oneOf" | "allOf" | "prefixItems" | "items", Value::Array(all)) => {
                all.iter_mut().for_each(|value| cut_prose(value, most));
            }
            (
                "items"
                | "additionalProperties"
                | "not"
                | "if"
                | "then"
                | "else"
                | "contains"
                | "propertyNames",
                value,
            ) => cut_prose(value, most),
            _ => {}
        }
    }
}

/// The names, types and choices in `schema`, `depth` levels of fields down. What it leaves out
/// is left open, never refused, so no call the server takes is ruled out.
fn outline(schema: &Value, depth: usize) -> Value {
    let mut out = serde_json::Map::new();

    for key in ["type", "enum", "const"] {
        if let Some(value) = schema.get(key) {
            out.insert(key.to_owned(), value.clone());
        }
    }

    if depth == 0 {
        out.remove("enum");
        return Value::Object(out);
    }

    if let Some(Value::Object(fields)) = schema.get("properties") {
        let fields: serde_json::Map<String, Value> = fields
            .iter()
            .map(|(name, field)| (name.clone(), outline(field, depth - 1)))
            .collect();
        out.insert("properties".to_owned(), Value::Object(fields));
    }

    if let Some(required) = schema.get("required") {
        out.insert("required".to_owned(), required.clone());
    }

    if let Some(items @ Value::Object(_)) = schema.get("items") {
        out.insert("items".to_owned(), outline(items, depth - 1));
    }

    Value::Object(out)
}

/// Leaves only the required fields in `schema`.
fn keep_required(schema: &mut Value) {
    let required: HashSet<String> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect();

    if let Some(Value::Object(fields)) = schema.get_mut("properties") {
        fields.retain(|name, _| required.contains(name));
    }
}

/// Whether each tool's agent name is not taken by an earlier one.
fn usable(server: &str, defs: &[McpToolDef]) -> Vec<bool> {
    let mut seen = HashSet::new();
    defs.iter()
        .map(|def| seen.insert(tool_name(server, &def.name)))
        .collect()
}

/// Every usable tool the user did not turn off. There is no cap on how many.
fn enabled(server: &str, defs: &[McpToolDef], off: &[String]) -> Vec<bool> {
    usable(server, defs)
        .into_iter()
        .zip(defs)
        .map(|(usable, def)| usable && !off.contains(&def.name))
        .collect()
}

/// The names of the tools the agent gets from a server.
pub(crate) fn enabled_names(server: &str, defs: &[McpToolDef], off: &[String]) -> Vec<String> {
    defs.iter()
        .zip(enabled(server, defs, off))
        .filter(|(_, on)| *on)
        .map(|(def, _)| def.name.clone())
        .collect()
}

/// Every tool of a server, as the app lists them.
pub(crate) fn tool_list(server: &str, defs: &[McpToolDef], off: &[String]) -> McpTools {
    let tools: Vec<McpTool> = defs
        .iter()
        .zip(usable(server, defs))
        .zip(enabled(server, defs, off))
        .map(|((def, usable), enabled)| McpTool {
            name: def.name.clone(),
            description: description_of(def),
            enabled,
            usable,
        })
        .collect();
    // Apps released with the cap warn past `limit`; the full count means they never do.
    let limit = u32::try_from(tools.len()).unwrap_or(u32::MAX);
    McpTools { tools, limit }
}

/// Every usable tool of a server, as Settings lists it with what the server says it does.
pub(crate) fn server_tools(server: &str, defs: &[McpToolDef]) -> Vec<ServerTool> {
    defs.iter()
        .zip(usable(server, defs))
        .filter(|(_, usable)| *usable)
        .map(|(def, _)| ServerTool {
            name: def.name.clone(),
            slug: ToolSlug::new(&tool_name(server, &def.name)),
            hint: hint_of(def),
        })
        .collect()
}

/// The tools turned off after turning `tool` on or off; other tools keep their state.
pub(crate) fn choose(off: &[String], tool: &str, on: bool) -> Vec<String> {
    let mut off: Vec<String> = off.iter().filter(|name| *name != tool).cloned().collect();

    if !on {
        off.push(tool.to_owned());
    }

    off
}

pub(crate) fn description_of(def: &McpToolDef) -> String {
    def.description
        .as_deref()
        .unwrap_or_default()
        .chars()
        .take(MAX_DESCRIPTION)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// What a server says of `def`, where that changes how Thingy treats the tool. It comes from the
/// tool's annotations, never its name. Destroying wins, so a tool said to do both asks.
pub(crate) fn hint_of(def: &McpToolDef) -> Option<ServerHint> {
    let said = &def.annotations;

    if said.destructive_hint == Some(true) {
        return Some(ServerHint::Destructive);
    }

    (said.read_only_hint == Some(true)).then_some(ServerHint::ReadOnly)
}

/// The agent tools the user turned on, from the ready servers' cached schemas, and what the
/// servers say of them.
pub(crate) fn custom_tools(
    reach: &Ways,
    owner: &Weak<User>,
    user: &str,
    rows: &[McpServerRow],
) -> (Vec<Arc<dyn Tool>>, ServerHints) {
    let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
    let mut said = ServerHints::new();

    for row in rows.iter().filter(|row| ready(row)) {
        let Some(custom) = &row.custom else {
            continue;
        };
        // Shared by the server's tools: a copy in each would hold every schema once per tool.
        let config = Arc::new(config_of(row, custom));
        let off: Arc<[String]> = custom.tools_off.as_slice().into();
        if custom.sign_in && custom.transport.proxied(&row.name) {
            continue;
        }

        let target = Target::of(
            &row.name,
            &custom.transport,
            &custom.url,
            &reach.networks,
            owner,
        );
        let host = match &target {
            Some(target @ Target::Http { .. }) => target.limited_by(user),
            _ => host_of(&custom.url),
        };
        let defs = &config.cached_tools;
        let on = enabled(&row.name, defs, &custom.tools_off);

        for (def, _) in defs.iter().zip(on).filter(|(_, on)| *on) {
            let name = tool_name(&row.name, &def.name);

            if let Some(hint) = hint_of(def) {
                said.insert(ToolSlug::new(&name), hint);
            }

            tools.push(Arc::new(CustomTool {
                reach: reach.clone(),
                target: target.clone(),
                owner: owner.clone(),
                config: config.clone(),
                label: custom.label.clone(),
                host: host.clone(),
                user: user.to_owned(),
                tool: def.name.clone(),
                name,
                description: format!(
                    "{} (from {}, a server the user added)",
                    description_of(def),
                    custom.label
                ),
                schema: fitted(&def.input_schema),
                off: off.clone(),
            }));
        }
    }

    (tools, said)
}

/// A tool of a server the user added.
struct CustomTool {
    reach: Ways,
    /// Where to reach the server directly; `None` when the registry does.
    target: Option<Target>,
    /// The user, to forget a login the server rejected.
    owner: Weak<User>,
    /// The server's config, registered on the first call.
    config: Arc<McpServerConfig>,
    label: String,
    host: String,
    user: String,
    /// The tool's name on its server.
    tool: String,
    /// The name the agent calls it by.
    name: String,
    description: String,
    schema: Value,
    /// The server's tools the user turned off.
    off: Arc<[String]>,
}

impl CustomTool {
    /// Reads and saves the server's tools again after it said it has no such tool, and what to
    /// tell the model when the list changed.
    async fn reread_tools(&self) -> Option<String> {
        let server = self.config.name.as_str();

        let reread = match &self.target {
            Some(target) => {
                let mac = self
                    .reach
                    .desktops
                    .link_of(&self.user, target.computer().map(|computer| &computer.id));
                let reread = self.reach.direct.connect(server, target, mac).await;

                if let (Ok(offered), Some(owner)) = (&reread, self.owner.upgrade()) {
                    owner.save_custom_tools(server, offered).await;
                }

                reread.map(|offered| offered.tools)
            }
            None => self.reach.registry.reconnect(server).await,
        };

        let after = match reread {
            Ok(after) => after,
            Err(error) => {
                log::warn!("mcp: unable to read the tools again; server={server} error={error:#}");
                return None;
            }
        };

        log::info!(
            "mcp: read the tools again after an unknown tool; server={server} tool={} count={}",
            self.tool,
            after.len()
        );
        tools_changed(
            server,
            &self.label,
            &self.tool,
            &self.config.cached_tools,
            &after,
            &self.off,
        )
    }

    /// Finds the link to the computer `target` runs on, once a call needs it.
    fn link_to(&self, target: &Target) -> impl FnOnce() -> direct::MacLink + Send + 'static {
        let (desktops, user) = (self.reach.desktops.clone(), self.user.clone());
        let computer = target.computer().map(|computer| computer.id);
        move || desktops.link_of(&user, computer.as_ref())
    }

    /// Calls a stdio server, which has no host to limit.
    async fn execute_stdio(
        &self,
        ctx: &ToolContext<'_>,
        target: &Target,
        args: Value,
    ) -> anyhow::Result<ToolResult> {
        let server = self.config.name.as_str();

        let result = self
            .reach
            .direct
            .call(server, target, self.link_to(target), &self.tool, args)
            .await;

        match result {
            Ok(result) => self.answered(ctx, result).await,
            Err(error) => {
                log::warn!("mcp: {server}/{} failed: {error:#}", self.tool);

                if unknown_tool(&format!("{error:#}"))
                    && let Some(changed) = self.reread_tools().await
                {
                    return Ok(ToolResult::failure(ctx.tool_call_id, changed));
                }

                Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    format!("{} could not run the tool: {error:#}", self.label),
                ))
            }
        }
    }

    /// The model's result of a call the server answered, reading its tools again when it said
    /// it has no such tool.
    async fn answered(
        &self,
        ctx: &ToolContext<'_>,
        result: McpToolCallResult,
    ) -> anyhow::Result<ToolResult> {
        if result.is_error
            && said(&result).iter().any(|text| unknown_tool(text))
            && let Some(changed) = self.reread_tools().await
        {
            return Ok(ToolResult::failure(ctx.tool_call_id, changed));
        }

        // A file comes at full size; `kept` keeps it and fits it to the model.
        Ok(kept::tool_result(result, ctx.tool_call_id))
    }
}

/// The text of an error result.
fn said(result: &McpToolCallResult) -> Vec<String> {
    if !result.is_error {
        return Vec::new();
    }

    result
        .content
        .iter()
        .filter_map(|content| content.as_text())
        .map(str::to_owned)
        .collect()
}

#[async_trait]
impl Tool for CustomTool {
    fn name(&self) -> &str {
        &self.name
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        self.schema.clone()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let server = self.config.name.as_str();

        if let Err(reason) = check_requirement(server).await {
            return Ok(ToolResult::failure(ctx.tool_call_id, reason));
        }

        let args = match ctx.args {
            Value::Object(_) => ctx.args.clone(),
            _ => json!({}),
        };

        if let Some(target) = self.target.as_ref().filter(|target| target.is_stdio()) {
            return self.execute_stdio(&ctx, target, args).await;
        }

        let url = self.config.url.as_deref().unwrap_or_default();

        if let Err(error) = recheck(url).await {
            log::warn!("mcp: {server} refused on recheck: {error}");
            return Ok(ToolResult::failure(ctx.tool_call_id, error.to_string()));
        }

        let permit = match LIMITS.begin(&self.host) {
            Ok(permit) => permit,
            Err(paused) => {
                log::info!(
                    "mcp: call not made, the host is resting; server={server} host={}",
                    self.host
                );
                return Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    paused.message(&self.label),
                ));
            }
        };
        let result = match &self.target {
            Some(target) => {
                self.reach
                    .direct
                    .call(server, target, self.link_to(target), &self.tool, args)
                    .await
            }
            None => {
                register(&self.reach.registry, &self.config).await?;
                self.reach
                    .registry
                    .call_tool(server, &self.tool, args)
                    .await
            }
        };
        reap_later(&self.reach.registry, &self.user);

        match result {
            Ok(result) => {
                let limited = said(&result)
                    .iter()
                    .any(|text| limited_text(&text.to_ascii_lowercase()));
                permit.finish(if limited {
                    Outcome::Limited
                } else {
                    Outcome::Ok
                });
                self.answered(&ctx, result).await
            }
            Err(error) => {
                log::warn!("mcp: {server}/{} failed: {error:#}", self.tool);

                if network_error(&error).is_none() {
                    permit.finish(outcome_of(&error));
                }

                if self.target.is_none()
                    && lost_login(&error)
                    && let Some(owner) = self.owner.upgrade()
                {
                    owner.drop_lost_mcp_login(server).await;
                    return Ok(ToolResult::failure(
                        ctx.tool_call_id,
                        format!(
                            "{} needs the user to sign in again under Apps in Thingy's menu.",
                            self.label
                        ),
                    ));
                }

                if unknown_tool(&format!("{error:#}"))
                    && let Some(changed) = self.reread_tools().await
                {
                    return Ok(ToolResult::failure(ctx.tool_call_id, changed));
                }

                if let Some(why) = network_error(&error) {
                    return Ok(ToolResult::failure(ctx.tool_call_id, why));
                }

                let auth = match &self.target {
                    Some(Target::Http { proxy: Some(_), .. }) => None,
                    Some(Target::Http { auth, .. }) => Some(auth.clone()),
                    _ => self
                        .config
                        .bearer_token
                        .as_ref()
                        .map(|token| Auth::Bearer(token.clone().into())),
                };

                if let Some(auth) = auth
                    && refused(url, &auth).await
                {
                    return Ok(ToolResult::failure(
                        ctx.tool_call_id,
                        format!(
                            "{} refused its credentials. Tell the user to change its sign-in \
                             under Apps in Thingy's menu.",
                            self.label
                        ),
                    ));
                }

                Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    format!("{} is not reachable right now.", self.label),
                ))
            }
        }
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(30)
    }

    fn max_output_bytes(&self) -> usize {
        MAX_OUTPUT_BYTES
    }

    fn concurrent(&self) -> bool {
        false
    }

    fn humanize(&self, _args: &Value) -> String {
        format!("{}: {}", self.label, self.tool.replace('_', " "))
    }
}

/// Agent tools, hints and deferred tool-search groups for local MCP servers
/// advertised by the user's linked computer.
pub(crate) fn local_desktop_tools(
    desktops: &Arc<Desktops>,
    user: &str,
    servers: &[(iroh::endpoint::Connection, LocalMcpServer)],
) -> (Vec<Arc<dyn Tool>>, ServerHints, Vec<Group>) {
    let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
    let mut said = ServerHints::new();
    let mut groups = Vec::new();

    for (_, server) in servers {
        let mut seen = HashSet::new();
        let mut count = 0usize;

        for def in &server.tools {
            let name = tool_name(&server.id, &def.name);
            if !seen.insert(name.clone()) {
                continue;
            }

            if def.destructive {
                said.insert(ToolSlug::new(&name), ServerHint::Destructive);
            } else if def.read_only {
                said.insert(ToolSlug::new(&name), ServerHint::ReadOnly);
            }

            let parsed_schema: Value = serde_json::from_str(&def.input_schema_json)
                .unwrap_or_else(|_| json!({"type": "object"}));
            let description = def
                .description
                .chars()
                .take(MAX_DESCRIPTION)
                .collect::<String>()
                .trim()
                .to_owned();

            tools.push(Arc::new(LocalDesktopTool {
                desktops: desktops.clone(),
                user: user.to_owned(),
                server_id: server.id.clone(),
                label: server.name.clone(),
                tool: def.name.clone(),
                name,
                description: format!(
                    "{description} (from {}, a local server on the user's computer)",
                    server.name
                ),
                schema: fitted(&parsed_schema),
            }));
            count += 1;
        }

        if count > 0 {
            groups
                .push(Group::custom(&server.id, &server.name).said(server.instructions.as_deref()));
        }
    }

    (tools, said, groups)
}

/// A tool executed on a local MCP server running on the user's linked computer.
struct LocalDesktopTool {
    desktops: Arc<Desktops>,
    user: String,
    server_id: String,
    label: String,
    tool: String,
    name: String,
    description: String,
    schema: Value,
}

#[async_trait]
impl Tool for LocalDesktopTool {
    fn name(&self) -> &str {
        &self.name
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        self.schema.clone()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let args = match ctx.args {
            Value::Object(_) => ctx.args.clone(),
            _ => json!({}),
        };

        match self
            .desktops
            .call_local_mcp(&self.user, &self.server_id, &self.tool, &args)
            .await
        {
            Ok(result) => Ok(kept::tool_result(result, ctx.tool_call_id)),
            Err(reason) => {
                log::warn!(
                    "local mcp: {}/{} failed: {reason}",
                    self.server_id,
                    self.tool
                );
                Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    format!("{} could not run the tool: {reason}", self.label),
                ))
            }
        }
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(135)
    }

    fn max_output_bytes(&self) -> usize {
        MAX_OUTPUT_BYTES
    }

    fn concurrent(&self) -> bool {
        false
    }

    fn humanize(&self, _args: &Value) -> String {
        format!("{}: {}", self.label, self.tool.replace('_', " "))
    }
}
