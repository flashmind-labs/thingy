//! The apps Thingy can use: connecting them, and what Thingy may do in each.
//!
//! Composio apps sign in on a web page the server hands out, and the bar
//! looks again until the app shows as connected.
//!
//! Fastmail and the MCP servers the user adds by URL sign in through the
//! browser back to this Mac (RFC 8252): a one-time listener on a free
//! loopback port (`Loopback`) takes the code, checks its state and passes it
//! to the server, which keeps the tokens. Sign-ins started by apps from
//! before that come back as `thingy://oauth` links instead (`mcp_link`).

use crate::{
    desktop::{self, LocalMcp},
    error::{DesktopError, Result, known},
    events::{CoreEvent, Events},
    platform::open_url,
    thingy::Thingy,
};
use serde::{Deserialize, Serialize};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use thingy_proto::{
    AddAppAccount, AddMcpServer, AddMcpServerWith, AppIntegration, AppKind, AppPermissions,
    AppTools, ComposioIntegration, ConnectApp, ConnectLink, ConnectMcpServer, FinishAppAuth,
    FinishMcpAuth, GetAppPermissions, GetAppTools, GetComposioIntegration, GetKitesurf, GetRayfish,
    GetTailscale, KitesurfState, ListApps, McpAuth, McpCallback, McpConnect, McpServer,
    McpTransport, PermissionLevel, RayfishState, RefreshAppTools, SearchApps, SecretText,
    SetAppPermissions, SetComposioIntegration, SetKitesurf, SetMcpAuth, StartAppAuth,
    StartTelegramAuth, SubmitTelegramCode, SubmitTelegramPassword, TailscaleState,
    TelegramAuthStep, ToolKind, desktop::is_local_mcp, mcp_callback,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::AbortHandle,
    time::timeout,
};
use url::Url;

/// How long a browser sign-in may take before the listener gives up: as
/// long as the server keeps a sign-in it started.
pub(super) const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// How long one browser request may take to arrive in full.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest request line and headers read from the browser.
const REQUEST_LIMIT: usize = 16 * 1024;
/// Where Fastmail sign-ins come back to.
const APP_PATH: &str = "/callback";
/// Where sign-ins to added MCP servers come back to.
const MCP_PATH: &str = "/mcp/callback";
/// What the id of every added MCP server starts with; no app's slug does.
const MCP_ID_PREFIX: &str = "mcp_";
/// What the app says when a server too old for a choice is asked for it.
const SERVER_TOO_OLD: &str = "Update Thingy's server to use this.";

/// How an app signs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// On a page the server hands out.
    Composio,
    /// Through a redirect to this Mac.
    Fastmail,
    /// In-app phone, code and optional 2FA password.
    Telegram,
}

impl From<AppKind> for Kind {
    fn from(kind: AppKind) -> Self {
        match kind {
            AppKind::Composio {} => Self::Composio,
            AppKind::Fastmail {} => Self::Fastmail,
            AppKind::Telegram {} => Self::Telegram,
        }
    }
}

/// An app as the Apps view lists it.
#[derive(Serialize)]
pub struct AppView {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub logo_url: Option<String>,
    pub connected: bool,
    /// False when the server lacks what the app needs to connect.
    pub configured: bool,
    pub kind: Kind,
    pub tool_count: Option<u32>,
}

impl From<AppIntegration> for AppView {
    fn from(app: AppIntegration) -> Self {
        Self {
            slug: app.slug,
            name: app.name,
            description: app.description,
            logo_url: app.logo_url,
            connected: app.connected,
            configured: app.configured,
            kind: app.kind.into(),
            tool_count: app.tool_count,
        }
    }
}

/// What Thingy may do in one app, as the permissions view shows it.
#[derive(Serialize)]
pub struct PermissionsView {
    /// `ask`, `allow` or `read`.
    pub level: &'static str,
    pub actions: Vec<ActionView>,
}

#[derive(Serialize)]
pub struct ActionView {
    pub tool: String,
    pub label: String,
    pub allowed: bool,
}

impl From<AppPermissions> for PermissionsView {
    fn from(permissions: AppPermissions) -> Self {
        Self {
            level: Into::<&'static str>::into(permissions.level),
            actions: permissions
                .actions
                .into_iter()
                .map(|a| ActionView {
                    tool: a.tool,
                    label: a.label,
                    allowed: a.allowed,
                })
                .collect(),
        }
    }
}

/// Every tool of an app, as the tools view groups them.
#[derive(Serialize)]
pub struct ToolsView {
    /// `ask`, `allow` or `read`.
    pub level: &'static str,
    pub tools: Vec<ToolView>,
}

#[derive(Serialize)]
pub struct ToolView {
    pub tool: String,
    pub name: String,
    pub label: String,
    /// `reads`, `acts`, `destroys` or `mac`.
    pub kind: &'static str,
    pub allowed: bool,
}

/// The tools view's name for what a tool does.
fn kind_name(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::Reads {} => "reads",
        ToolKind::Acts {} => "acts",
        ToolKind::Destroys {} => "destroys",
        ToolKind::Mac {} => "mac",
    }
}

impl From<AppTools> for ToolsView {
    fn from(listed: AppTools) -> Self {
        Self {
            level: Into::<&'static str>::into(listed.level),
            tools: listed
                .tools
                .into_iter()
                .map(|tool| ToolView {
                    kind: kind_name(tool.kind),
                    tool: tool.tool,
                    name: tool.name,
                    label: tool.label,
                    allowed: tool.allowed,
                })
                .collect(),
        }
    }
}

/// Browser sign-ins: one to an app at a time, so Cancel can stop its
/// listener, and one to an added MCP server, which a newer one replaces.
/// Clones share the ones under way.
#[derive(Clone)]
pub struct SignIn {
    thingy: Arc<Thingy>,
    events: Events,
    local_mcp: LocalMcp,
    task: Arc<Mutex<Option<AbortHandle>>>,
    mcp_task: Arc<Mutex<Option<AbortHandle>>>,
}

impl SignIn {
    pub fn new(thingy: Arc<Thingy>, events: Events) -> Self {
        Self::with_local_mcp(thingy, events, LocalMcp::empty())
    }

    pub fn with_local_mcp(thingy: Arc<Thingy>, events: Events, local_mcp: LocalMcp) -> Self {
        Self {
            thingy,
            events,
            local_mcp,
            task: Arc::default(),
            mcp_task: Arc::default(),
        }
    }

    pub fn local_mcp(&self) -> &LocalMcp {
        &self.local_mcp
    }

    /// Opens the app's sign-in page. A Composio app returns at once and
    /// shows as connected once the page is done; Fastmail returns when the
    /// browser comes back, connected. `add` signs in another Fastmail
    /// account instead of reconnecting the first.
    pub async fn connect(&self, slug: String, kind: Kind, add: bool) -> Result<()> {
        if kind == Kind::Composio {
            let ConnectLink { url } = self.thingy.call(ConnectApp { slug }).await?;
            return open_url(&url);
        }

        if kind == Kind::Telegram {
            return Err(DesktopError::BadRequest(
                "Telegram signs in with phone and code in Settings > Apps.".into(),
            ));
        }

        self.sign_in(slug, add).await
    }

    /// Stops waiting for a browser sign-in.
    pub fn cancel(&self) {
        replace(&self.task, None);
    }

    /// Adds a server reached over `transport`. One that needs a sign-in
    /// opens it in the browser and comes back not connected yet; `done`
    /// hears how the sign-in ended: None when it connected, or why it did
    /// not. A server too old for it still takes an HTTP server with no sign-in,
    /// OAuth or a bearer token; anything else asks for a newer server.
    pub async fn add_mcp_server_with(
        &self,
        name: String,
        transport: McpTransport,
        done: impl FnOnce(Option<String>) + Send + 'static,
    ) -> Result<McpServer> {
        let loopback = Loopback::bind(MCP_PATH).await?;
        let redirect_uri = Some(loopback.redirect_uri("127.0.0.1")?);
        let added = known(
            self.thingy
                .call(AddMcpServerWith {
                    name: name.clone(),
                    transport: transport.clone(),
                    redirect_uri: redirect_uri.clone(),
                })
                .await,
        )?;

        let connect = match added {
            Some(connect) => connect,
            None => {
                let (url, token) = older_add(transport)?;
                self.thingy
                    .call(AddMcpServer {
                        name,
                        url,
                        redirect_uri,
                        token,
                    })
                    .await?
            }
        };
        self.follow_mcp(loopback, connect, done)
    }

    /// Adds a local MCP server saved only on this computer. One that asks for
    /// OAuth opens it in the browser and finishes back on `loopback`.
    pub async fn add_local_mcp_server(
        &self,
        name: String,
        transport: McpTransport,
        done: impl FnOnce(Option<String>) + Send + 'static,
    ) -> Result<McpServer> {
        let loopback = Loopback::bind(MCP_PATH).await?;
        let redirect_uri = Some(loopback.redirect_uri("127.0.0.1")?);
        let connect = self.local_mcp.add(name, transport, redirect_uri).await?;
        self.follow_local_mcp(loopback, connect, done)
    }

    /// Changes how Thingy signs in to the HTTP server `id`, then connects
    /// it again as `connect_mcp_server` does.
    pub async fn set_mcp_auth(
        &self,
        id: String,
        auth: McpAuth,
        done: impl FnOnce(Option<String>) + Send + 'static,
    ) -> Result<McpServer> {
        let loopback = Loopback::bind(MCP_PATH).await?;
        let redirect_uri = Some(loopback.redirect_uri("127.0.0.1")?);
        if is_local_mcp(&id) {
            let connect = self.local_mcp.set_auth(&id, auth, redirect_uri).await?;
            return self.follow_local_mcp(loopback, connect, done);
        }

        let connect = known(
            self.thingy
                .call(SetMcpAuth {
                    id,
                    auth,
                    redirect_uri,
                })
                .await,
        )?
        .ok_or_else(|| DesktopError::BadRequest(SERVER_TOO_OLD.into()))?;
        self.follow_mcp(loopback, connect, done)
    }

    /// Connects server `id` again, signing in again when it has to, as
    /// `add_mcp_server_with` does.
    pub async fn connect_mcp_server(
        &self,
        id: String,
        done: impl FnOnce(Option<String>) + Send + 'static,
    ) -> Result<McpServer> {
        let loopback = Loopback::bind(MCP_PATH).await?;
        let redirect_uri = Some(loopback.redirect_uri("127.0.0.1")?);
        if is_local_mcp(&id) {
            let connect = self.local_mcp.reconnect(&id, redirect_uri).await?;
            return self.follow_local_mcp(loopback, connect, done);
        }

        let connect = self
            .thingy
            .call(ConnectMcpServer { id, redirect_uri })
            .await?;
        self.follow_mcp(loopback, connect, done)
    }

    fn follow_local_mcp(
        &self,
        loopback: Loopback,
        connect: McpConnect,
        done: impl FnOnce(Option<String>) + Send + 'static,
    ) -> Result<McpServer> {
        let Some(url) = connect.auth_url else {
            return Ok(connect.server);
        };

        let state = state_of(&url);
        open_url(&url)?;

        if !redirects_to_loopback(&url) {
            return Ok(connect.server);
        }

        let local_mcp = self.local_mcp.clone();
        let task = tokio::spawn(async move {
            let finished = loopback
                .wait(state, SIGN_IN_TIMEOUT, |callback| async move {
                    local_mcp.finish_sign_in(callback).await
                })
                .await;
            done(finished.err().map(|e| e.to_string()));
        });
        replace(&self.mcp_task, Some(task.abort_handle()));

        Ok(connect.server)
    }

    /// Opens the sign-in `connect` asks for, if any, and waits for it in
    /// the background on `loopback`.
    fn follow_mcp(
        &self,
        loopback: Loopback,
        connect: McpConnect,
        done: impl FnOnce(Option<String>) + Send + 'static,
    ) -> Result<McpServer> {
        let Some(url) = connect.auth_url else {
            return Ok(connect.server);
        };

        let state = state_of(&url);
        open_url(&url)?;

        // The server falls back to `thingy://oauth` when the MCP server refuses a loopback
        // redirect. That link comes back through `open_link`, so nothing listens here.
        if !redirects_to_loopback(&url) {
            return Ok(connect.server);
        }

        let thingy = self.thingy.clone();
        let task = tokio::spawn(async move {
            let finished = loopback
                .wait(state, SIGN_IN_TIMEOUT, |callback| async move {
                    thingy.finish_mcp_sign_in(callback).await
                })
                .await;
            done(finished.err().map(|e| e.to_string()));
        });
        replace(&self.mcp_task, Some(task.abort_handle()));

        Ok(connect.server)
    }

    /// Signs in to `slug` through this computer when the assistant asks,
    /// as the one sign-in under way, which Cancel on the Apps page also
    /// stops. The windows hear `AppConnected` once it is done.
    pub fn connector(&self) -> desktop::Connector {
        let me = self.clone();
        Box::new(move |slug, add| {
            let me = me.clone();
            Box::pin(async move {
                let signed_in = me
                    .sign_in(slug.clone(), add)
                    .await
                    .map_err(|e| e.to_string());

                if signed_in.is_ok() {
                    me.events.send(CoreEvent::AppConnected(slug));
                }

                signed_in
            })
        })
    }

    /// Runs `sign_in_here` as the one sign-in under way, so Cancel stops it.
    async fn sign_in(&self, slug: String, add: bool) -> Result<()> {
        let task = tokio::spawn(sign_in_here(self.thingy.clone(), slug, add));
        replace(&self.task, Some(task.abort_handle()));

        match task.await {
            Ok(done) => done,
            Err(e) if e.is_cancelled() => Err(DesktopError::BadRequest("cancelled".into())),
            Err(e) => Err(anyhow::Error::from(e).into()),
        }
    }
}

/// The URL and token `AddMcpServer` takes for `transport`, for a server
/// that does not know `AddMcpServerWith`; an error for what it cannot add.
fn older_add(transport: McpTransport) -> Result<(String, Option<SecretText>)> {
    match transport {
        McpTransport::Http {
            url,
            auth: McpAuth::None | McpAuth::OAuth,
        } => Ok((url, None)),
        McpTransport::Http {
            url,
            auth: McpAuth::Bearer { token },
        } => Ok((url, Some(token))),
        _ => Err(DesktopError::BadRequest(SERVER_TOO_OLD.into())),
    }
}

/// Stops the sign-in under way in `slot`, if any, and keeps `task` instead.
fn replace(slot: &Mutex<Option<AbortHandle>>, task: Option<AbortHandle>) {
    let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());

    if let Some(old) = slot.take() {
        old.abort();
    }
    *slot = task;
}

impl Thingy {
    pub async fn list_apps(&self) -> Result<Vec<AppView>> {
        let apps = self.call(ListApps { telegram: true }).await?;
        Ok(apps.into_iter().map(AppView::from).collect())
    }

    pub async fn search_apps(&self, query: String) -> Result<Vec<AppView>> {
        let apps = self
            .call(SearchApps {
                query,
                telegram: true,
            })
            .await?;
        Ok(apps.into_iter().map(AppView::from).collect())
    }

    pub async fn start_telegram_auth(&self, phone: String, add: bool) -> Result<TelegramAuthStep> {
        self.call(StartTelegramAuth { phone, add }).await
    }

    pub async fn submit_telegram_code(
        &self,
        account_id: String,
        code: String,
    ) -> Result<TelegramAuthStep> {
        self.call(SubmitTelegramCode { account_id, code }).await
    }

    pub async fn submit_telegram_password(
        &self,
        account_id: String,
        password: String,
    ) -> Result<TelegramAuthStep> {
        self.call(SubmitTelegramPassword {
            account_id,
            password: SecretText::new(password),
        })
        .await
    }

    pub async fn composio_integration(&self) -> Result<ComposioIntegration> {
        self.call(GetComposioIntegration {}).await
    }

    pub async fn set_composio_integration(
        &self,
        api_key: Option<String>,
    ) -> Result<ComposioIntegration> {
        self.call(SetComposioIntegration {
            api_key: api_key.map(SecretText::new),
        })
        .await
    }

    /// The user's Rayfish networks; `None` from a server too old to have them.
    pub async fn rayfish(&self) -> Result<Option<RayfishState>> {
        known(self.call(GetRayfish {}).await)
    }

    /// The user's tailnet; `None` likewise.
    pub async fn tailscale(&self) -> Result<Option<TailscaleState>> {
        known(self.call(GetTailscale {}).await)
    }

    /// Whether the server's browser runs over CDP on Kitesurf; `None` from an older server.
    pub async fn kitesurf(&self) -> Result<Option<KitesurfState>> {
        known(self.call(GetKitesurf {}).await)
    }

    pub async fn set_kitesurf(&self, enabled: bool) -> Result<KitesurfState> {
        self.call(SetKitesurf { enabled }).await
    }

    pub async fn app_permissions(&self, slug: String) -> Result<PermissionsView> {
        Ok(self.call(GetAppPermissions { slug }).await?.into())
    }

    /// Every tool of an app, an added server (by id) or this Mac (`mac`).
    pub async fn app_tools(&self, slug: String) -> Result<ToolsView> {
        Ok(self.call(GetAppTools { slug }).await?.into())
    }

    /// Re-fetches the tool list for app `slug`, bypassing server caches.
    /// Falls back to `GetAppTools` on servers that do not yet support `RefreshAppTools`.
    pub async fn refresh_app_tools(&self, slug: String) -> Result<ToolsView> {
        match known(self.call(RefreshAppTools { slug: slug.clone() }).await)? {
            Some(tools) => Ok(tools.into()),
            None => self.app_tools(slug).await,
        }
    }

    /// `level` is `ask`, `allow` or `read`; `allowed` names the actions that
    /// skip asking under `ask`.
    pub async fn set_app_permissions(
        &self,
        slug: String,
        level: &str,
        allowed: Vec<String>,
    ) -> Result<()> {
        let level = level
            .parse::<PermissionLevel>()
            .map_err(|_| DesktopError::BadRequest(format!("no permission level {level}")))?;
        self.call(SetAppPermissions {
            slug,
            level,
            allowed,
        })
        .await
    }

    /// Passes an MCP sign-in's code to the server.
    pub async fn finish_mcp_sign_in(&self, callback: McpCallback) -> Result<()> {
        let McpCallback {
            code,
            state,
            issuer,
        } = callback;
        self.call(FinishMcpAuth {
            code,
            state,
            issuer,
        })
        .await?;
        Ok(())
    }
}

/// What a `thingy://oauth` link brings back from an MCP sign-in an older
/// app started.
pub enum McpLink {
    /// Cancelled on the page: nothing to finish.
    Cancelled,
    Finish(McpCallback),
}

/// The MCP sign-in `url` brings back; None for any other link.
pub fn mcp_link(url: &str) -> Option<McpLink> {
    if !url.starts_with("thingy://oauth") {
        return None;
    }

    Some(mcp_callback(url).map_or(McpLink::Cancelled, McpLink::Finish))
}

/// What the browser brought back to the redirect.
#[derive(Debug, PartialEq, Eq)]
enum Redirect {
    Code(McpCallback),
    /// The user cancelled, or the provider refused, with its reason and
    /// the state it sent back, if any.
    Refused {
        why: String,
        state: Option<String>,
    },
    /// Some other request, such as the favicon.
    Other,
}

/// A one-time listener on a free port of 127.0.0.1 that a browser sign-in
/// redirects to.
pub(super) struct Loopback {
    listener: TcpListener,
    path: &'static str,
}

impl Loopback {
    pub(super) async fn bind(path: &'static str) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(anyhow::Error::from)?;
        Ok(Self { listener, path })
    }

    /// The redirect to give the server, naming this listener by `host`.
    pub(super) fn redirect_uri(&self, host: &str) -> Result<String> {
        let port = self
            .listener
            .local_addr()
            .map_err(anyhow::Error::from)?
            .port();
        Ok(format!("http://{host}:{port}{}", self.path))
    }

    /// Waits up to `limit` for the redirect that carries `state`, hands
    /// its code to `finish` and tells the browser how that went. Requests
    /// with another state are refused and it waits on; it closes once the
    /// sign-in ends.
    pub(super) async fn wait<F, Fut>(
        self,
        state: Option<String>,
        limit: Duration,
        finish: F,
    ) -> Result<()>
    where
        F: FnOnce(McpCallback) -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        let ours = |sent: Option<&str>| state.is_none() || sent == state.as_deref();
        let waited = timeout(limit, async {
            loop {
                let (mut stream, _) = self.listener.accept().await.map_err(anyhow::Error::from)?;
                let redirect = match timeout(REQUEST_TIMEOUT, read_target(&mut stream)).await {
                    Ok(Some(target)) => redirect(&target, self.path),
                    _ => continue,
                };

                match redirect {
                    Redirect::Other => reply(&mut stream, 404, &NOT_FOUND).await,
                    Redirect::Code(callback) if !ours(Some(&callback.state)) => {
                        reply(&mut stream, 400, &NOT_OURS).await;
                    }
                    Redirect::Refused {
                        state: Some(sent), ..
                    } if !ours(Some(&sent)) => {
                        reply(&mut stream, 400, &NOT_OURS).await;
                    }
                    Redirect::Refused { why, .. } => {
                        reply(&mut stream, 400, &CANCELLED).await;
                        return Err(DesktopError::BadRequest(why));
                    }
                    Redirect::Code(callback) => {
                        let finished = finish(callback).await;
                        let (status, page) = match finished {
                            Ok(()) => (200, &CONNECTED),
                            Err(_) => (500, &FAILED),
                        };
                        reply(&mut stream, status, page).await;
                        return finished;
                    }
                }
            }
        })
        .await;

        waited.map_err(|_| DesktopError::BadRequest("the sign-in took too long".into()))?
    }
}

/// What the browser shows after a redirect: a heading, a line under it and
/// whether it went well, which colours the mark.
struct Page {
    title: &'static str,
    text: &'static str,
    ok: bool,
}

const CONNECTED: Page = Page {
    title: "Connected",
    text: "You can close this tab and go back to Thingy.",
    ok: true,
};
const CANCELLED: Page = Page {
    title: "Sign-in cancelled",
    text: "You can close this tab and try again in Thingy.",
    ok: false,
};
const FAILED: Page = Page {
    title: "Could not connect",
    text: "Thingy could not finish connecting. Go back to Thingy and try again.",
    ok: false,
};
/// A redirect from a sign-in Thingy did not start.
const NOT_OURS: Page = Page {
    title: "Not this sign-in",
    text: "This is not the sign-in Thingy started. Go back to Thingy and connect again.",
    ok: false,
};
const NOT_FOUND: Page = Page {
    title: "Not found",
    text: "There is nothing here. Go back to Thingy.",
    ok: false,
};

/// The page around a `Page`, in the app's colours, light or dark with the
/// system. Self-contained: the browser loads nothing else.
const PAGE: &str = include_str!("sign_in_page.html");

/// The `state` of the sign-in at `url`.
fn state_of(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    url.query_pairs()
        .find(|(key, _)| key == "state")
        .map(|(_, value)| value.into_owned())
}

/// Whether sign-in page `url` sends the browser back to a loopback address.
fn redirects_to_loopback(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| {
        url.query_pairs()
            .any(|(key, value)| key == "redirect_uri" && value.starts_with("http://"))
    })
}

/// Listens on a loopback port, starts the sign-in with it and passes the
/// code that comes back to the server. `add` signs in another account.
/// `slug` may also be the id of an MCP server the assistant just added.
async fn sign_in_here(thingy: Arc<Thingy>, slug: String, add: bool) -> Result<()> {
    if slug.starts_with(MCP_ID_PREFIX) {
        return sign_in_to_server(thingy, slug).await;
    }

    let loopback = Loopback::bind(APP_PATH).await?;
    // Fastmail was first registered with `localhost`; keep giving it that.
    let redirect_uri = loopback.redirect_uri("localhost")?;
    let ConnectLink { url } = if add {
        thingy
            .call(AddAppAccount {
                slug: slug.clone(),
                redirect_uri,
            })
            .await?
    } else {
        thingy
            .call(StartAppAuth {
                slug: slug.clone(),
                redirect_uri,
            })
            .await?
    };
    let state = state_of(&url);
    open_url(&url)?;
    loopback
        .wait(state, SIGN_IN_TIMEOUT, |callback| async move {
            let McpCallback {
                code,
                state,
                issuer,
            } = callback;
            thingy
                .call(FinishAppAuth {
                    slug,
                    code,
                    state,
                    issuer,
                })
                .await
        })
        .await
}

/// Signs in to the added MCP server `id` and returns once it is connected.
async fn sign_in_to_server(thingy: Arc<Thingy>, id: String) -> Result<()> {
    let loopback = Loopback::bind(MCP_PATH).await?;
    let redirect_uri = Some(loopback.redirect_uri("127.0.0.1")?);
    let connect = thingy
        .call(SetMcpAuth {
            id,
            auth: McpAuth::OAuth,
            redirect_uri,
        })
        .await?;
    let Some(url) = connect.auth_url else {
        return Ok(());
    };

    let state = state_of(&url);
    open_url(&url)?;
    loopback
        .wait(state, SIGN_IN_TIMEOUT, |callback| async move {
            thingy.finish_mcp_sign_in(callback).await
        })
        .await
}

/// The path and query of the request on `stream`.
async fn read_target(stream: &mut TcpStream) -> Option<String> {
    let mut read = Vec::new();
    let mut buffer = [0; 2048];

    while !read.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut buffer).await.ok()?;

        if n == 0 || read.len() + n > REQUEST_LIMIT {
            return None;
        }

        read.extend_from_slice(&buffer[..n]);
    }

    let line = String::from_utf8_lossy(&read).lines().next()?.to_owned();
    let mut parts = line.split(' ');
    (parts.next()? == "GET").then_some(())?;
    parts.next().map(str::to_owned)
}

/// What the request for `target` brought back, if it is for `path`.
fn redirect(target: &str, path: &str) -> Redirect {
    let Ok(url) = Url::parse(&format!("http://localhost{target}")) else {
        return Redirect::Other;
    };

    if url.path() != path {
        return Redirect::Other;
    }

    let get = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };

    match (get("code"), get("state")) {
        (Some(code), Some(state)) => Redirect::Code(McpCallback {
            code,
            state,
            issuer: get("iss"),
        }),
        (_, state) => Redirect::Refused {
            why: get("error_description")
                .or_else(|| get("error"))
                .unwrap_or_else(|| "sign-in was cancelled".into()),
            state,
        },
    }
}

async fn reply(stream: &mut TcpStream, status: u16, page: &Page) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let body = PAGE
        .replace("{state}", if page.ok { "ok" } else { "bad" })
        .replace("{title}", page.title)
        .replace("{text}", page.text);
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}
