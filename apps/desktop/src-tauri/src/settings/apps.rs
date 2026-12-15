//! The apps Thingy can use: connecting them, and what Thingy may do in each.
//!
//! Composio apps sign in on a web page the server hands out, and the bar
//! looks again until the app shows as connected. Fastmail only redirects to
//! `http://localhost`, so this Mac listens there for the one-time code and
//! passes it to the server, which keeps the tokens.
//!
//! MCP servers the user adds by URL sign in through the web page at
//! `mcp_callback_url()`, which hands the code to `thingy://oauth`; `open_link`
//! passes it on to the server.

use crate::{
    bar,
    bar::app::open_url,
    desktop,
    error::{DesktopError, Result},
    thingy::{Service, Thingy},
};
use serde::{Deserialize, Serialize};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State};
use thingy_proto::{
    AddAppAccount, AddMcpServer, AppAccount, AppIntegration, AppKind, AppPermissions, AppTools,
    ConnectApp, ConnectLink, ConnectMcpServer, DisconnectApp, FinishAppAuth, FinishMcpAuth,
    GetAppPermissions, GetAppTools, ListAppAccounts, ListApps, ListMcpServers, ListMcpTools,
    McpCallback, McpConnect, McpServer, McpTools, PermissionLevel, RemoveAppAccount,
    RemoveMcpServer, SetAppPermissions, SetMcpTool, StartAppAuth, ToolKind, mcp_callback,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::AbortHandle,
    time::timeout,
};
use url::Url;

/// How long a browser sign-in may take before the listener gives up.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// How long one browser request may take to arrive in full.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest request line and headers read from the browser.
const REQUEST_LIMIT: usize = 16 * 1024;

/// How an app signs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// On a page the server hands out.
    Composio,
    /// Through a redirect to this Mac.
    Fastmail,
}

impl From<AppKind> for Kind {
    fn from(kind: AppKind) -> Self {
        match kind {
            AppKind::Composio {} => Self::Composio,
            AppKind::Fastmail {} => Self::Fastmail,
        }
    }
}

/// An app as the Apps view lists it.
#[derive(Serialize)]
pub struct AppView {
    slug: String,
    name: String,
    description: String,
    logo_url: Option<String>,
    connected: bool,
    /// False when the server lacks what the app needs to connect.
    configured: bool,
    kind: Kind,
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
        }
    }
}

/// What Thingy may do in one app, as the permissions view shows it.
#[derive(Serialize)]
pub struct PermissionsView {
    /// `ask`, `allow` or `read`.
    level: &'static str,
    actions: Vec<ActionView>,
}

#[derive(Serialize)]
pub struct ActionView {
    tool: String,
    label: String,
    allowed: bool,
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
    level: &'static str,
    tools: Vec<ToolView>,
}

#[derive(Serialize)]
pub struct ToolView {
    tool: String,
    name: String,
    label: String,
    /// `reads`, `acts`, `destroys` or `mac`.
    kind: &'static str,
    allowed: bool,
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

/// The browser sign-in under way, so Cancel can stop its listener.
#[derive(Default)]
pub struct SignIn(Mutex<Option<AbortHandle>>);

impl SignIn {
    /// Stops the sign-in under way, if any, and keeps `task` instead.
    fn replace(&self, task: Option<AbortHandle>) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());

        if let Some(old) = slot.take() {
            old.abort();
        }
        *slot = task;
    }
}

#[tauri::command]
pub async fn list_apps(thingy: Service<'_>) -> Result<Vec<AppView>> {
    let apps = thingy.call(ListApps {}).await?;
    Ok(apps.into_iter().map(AppView::from).collect())
}

/// Opens the app's sign-in page. A Composio app returns at once and shows
/// as connected once the page is done; Fastmail returns when the browser
/// comes back, connected. `add` signs in another Fastmail account instead
/// of reconnecting the first.
#[tauri::command]
pub async fn connect_app(
    thingy: Service<'_>,
    sign_in: State<'_, SignIn>,
    slug: String,
    kind: Kind,
    add: Option<bool>,
) -> Result<()> {
    if kind == Kind::Composio {
        let ConnectLink { url } = thingy.call(ConnectApp { slug }).await?;
        return open_url(url);
    }

    sign_in_tracked(thingy.inner().clone(), &sign_in, slug, add.unwrap_or(false)).await
}

/// Signs in to `slug` through this Mac when the assistant asks, with the
/// Apps page's listener, which Cancel there also stops. Apps hears
/// `app-connected` once it is done.
pub(crate) fn connector(app: AppHandle) -> desktop::Connector {
    Box::new(move |slug, add| {
        let app = app.clone();
        Box::pin(async move {
            let thingy = app.state::<Arc<Thingy>>().inner().clone();
            let signed_in = sign_in_tracked(thingy, &app.state::<SignIn>(), slug.clone(), add)
                .await
                .map_err(|e| e.to_string());

            if signed_in.is_ok() {
                let _ = app.emit_to("bar", "app-connected", slug);
            }

            signed_in
        })
    })
}

/// Runs `sign_in_here` as the one sign-in under way, so Cancel stops it.
async fn sign_in_tracked(
    thingy: Arc<Thingy>,
    sign_in: &SignIn,
    slug: String,
    add: bool,
) -> Result<()> {
    let task = tokio::spawn(sign_in_here(thingy, slug, add));
    sign_in.replace(Some(task.abort_handle()));

    match task.await {
        Ok(done) => done,
        Err(e) if e.is_cancelled() => Err(DesktopError::BadRequest("cancelled".into())),
        Err(e) => Err(anyhow::Error::from(e).into()),
    }
}

/// Stops waiting for a browser sign-in.
#[tauri::command]
pub fn cancel_app_sign_in(sign_in: State<'_, SignIn>) {
    sign_in.replace(None);
}

#[tauri::command]
pub async fn disconnect_app(thingy: Service<'_>, slug: String) -> Result<()> {
    thingy.call(DisconnectApp { slug }).await
}

/// The accounts of an app that connects several, such as Fastmail, the
/// agent's default first.
#[tauri::command]
pub async fn list_app_accounts(thingy: Service<'_>, slug: String) -> Result<Vec<AppAccount>> {
    thingy.call(ListAppAccounts { slug }).await
}

/// Disconnects one account of `slug`, by `AppAccount::id`.
#[tauri::command]
pub async fn remove_app_account(thingy: Service<'_>, slug: String, id: String) -> Result<()> {
    thingy.call(RemoveAppAccount { slug, id }).await
}

#[tauri::command]
pub async fn app_permissions(thingy: Service<'_>, slug: String) -> Result<PermissionsView> {
    Ok(thingy.call(GetAppPermissions { slug }).await?.into())
}

/// Every tool of an app, an added server (by id) or this Mac (`mac`).
#[tauri::command]
pub async fn app_tools(thingy: Service<'_>, slug: String) -> Result<ToolsView> {
    Ok(thingy.call(GetAppTools { slug }).await?.into())
}

/// `level` is `ask`, `allow` or `read`; `allowed` names the actions that
/// skip asking under `ask`.
#[tauri::command]
pub async fn set_app_permissions(
    thingy: Service<'_>,
    slug: String,
    level: String,
    allowed: Vec<String>,
) -> Result<()> {
    let level = level
        .parse::<PermissionLevel>()
        .map_err(|_| DesktopError::BadRequest(format!("no permission level {level}")))?;
    thingy
        .call(SetAppPermissions {
            slug,
            level,
            allowed,
        })
        .await
}

#[tauri::command]
pub async fn list_mcp_servers(thingy: Service<'_>) -> Result<Vec<McpServer>> {
    thingy.call(ListMcpServers {}).await
}

/// Adds a server by its URL. One that needs a sign-in opens it in the
/// browser and comes back not connected yet; the link back finishes it.
#[tauri::command]
pub async fn add_mcp_server(thingy: Service<'_>, name: String, url: String) -> Result<McpServer> {
    open_sign_in(thingy.call(AddMcpServer { name, url }).await?)
}

/// Connects server `id` again, signing in again when it has to.
#[tauri::command]
pub async fn connect_mcp_server(thingy: Service<'_>, id: String) -> Result<McpServer> {
    open_sign_in(thingy.call(ConnectMcpServer { id }).await?)
}

/// Every tool server `id` lists, and which of them Thingy uses.
#[tauri::command]
pub async fn list_mcp_tools(thingy: Service<'_>, id: String) -> Result<McpTools> {
    thingy.call(ListMcpTools { id }).await
}

/// Turns one tool of server `id` on or off for Thingy.
#[tauri::command]
pub async fn set_mcp_tool(
    thingy: Service<'_>,
    id: String,
    tool: String,
    enabled: bool,
) -> Result<McpTools> {
    thingy.call(SetMcpTool { id, tool, enabled }).await
}

#[tauri::command]
pub async fn remove_mcp_server(thingy: Service<'_>, id: String) -> Result<()> {
    thingy.call(RemoveMcpServer { id }).await
}

fn open_sign_in(connect: McpConnect) -> Result<McpServer> {
    if let Some(url) = connect.auth_url {
        open_url(url)?;
    }

    Ok(connect.server)
}

/// Takes a `thingy://` link macOS opened Thingy with. An MCP sign-in goes to
/// the server, then Apps opens and the bar hears `mcp-signed-in` with
/// `null`, or why it failed.
pub fn open_link(app: &AppHandle, url: &str) {
    if url.starts_with("thingy://login") {
        return crate::thingy::login::open_link(app, url);
    }

    if url.starts_with(crate::thingy::assistant::LINK) {
        return crate::thingy::assistant::open_link(app, url);
    }

    if !url.starts_with("thingy://oauth") {
        return;
    }

    let Some(McpCallback {
        code,
        state,
        issuer,
    }) = mcp_callback(url)
    else {
        // Cancelled on the page: nothing to finish.
        bar::show(app, Some("apps"));
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let thingy = app.state::<Arc<Thingy>>().inner().clone();
        let finished = thingy
            .call(FinishMcpAuth {
                code,
                state,
                issuer,
            })
            .await;
        let failed = finished.err().map(|e| e.to_string());
        bar::show(&app, Some("apps"));
        let _ = app.emit_to("bar", "mcp-signed-in", failed);
    });
}

/// What the browser brought back to the redirect.
#[derive(Debug, PartialEq, Eq)]
enum Redirect {
    Code {
        code: String,
        state: String,
        issuer: Option<String>,
    },
    /// The user cancelled, or the provider refused, with its reason.
    Refused(String),
    /// Some other request, such as the favicon.
    Other,
}

/// Listens on a loopback port, starts the sign-in with it and passes the
/// code that comes back to the server. `add` signs in another account.
async fn sign_in_here(thingy: Arc<Thingy>, slug: String, add: bool) -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(anyhow::Error::from)?;
    let port = listener.local_addr().map_err(anyhow::Error::from)?.port();
    let redirect_uri = format!("http://localhost:{port}/callback");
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
    open_url(url)?;
    timeout(SIGN_IN_TIMEOUT, async {
        loop {
            let (mut stream, _) = listener.accept().await.map_err(anyhow::Error::from)?;
            let redirect = match timeout(REQUEST_TIMEOUT, read_target(&mut stream)).await {
                Ok(Some(target)) => redirect(&target),
                _ => continue,
            };

            match redirect {
                Redirect::Other => reply(&mut stream, 404, "Not found").await,
                Redirect::Refused(why) => {
                    reply(
                        &mut stream,
                        400,
                        "Sign-in was cancelled. You can close this tab and try again in Thingy.",
                    )
                    .await;
                    return Err(DesktopError::BadRequest(why));
                }
                Redirect::Code {
                    code,
                    state,
                    issuer,
                } => {
                    let finished = thingy
                        .call(FinishAppAuth {
                            slug,
                            code,
                            state,
                            issuer,
                        })
                        .await;
                    let (status, text) = match finished {
                        Ok(()) => (200, "Connected. You can go back to Thingy."),
                        Err(_) => (
                            500,
                            "Thingy could not finish connecting. Go back to Thingy and try again.",
                        ),
                    };
                    reply(&mut stream, status, text).await;
                    return finished;
                }
            }
        }
    })
    .await
    .map_err(|_| DesktopError::BadRequest("the sign-in took too long".into()))?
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

fn redirect(target: &str) -> Redirect {
    let Ok(url) = Url::parse(&format!("http://localhost{target}")) else {
        return Redirect::Other;
    };

    if url.path() != "/callback" {
        return Redirect::Other;
    }

    let get = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };

    match (get("code"), get("state")) {
        (Some(code), Some(state)) => Redirect::Code {
            code,
            state,
            issuer: get("iss"),
        },
        _ => Redirect::Refused(
            get("error_description")
                .or_else(|| get("error"))
                .unwrap_or_else(|| "sign-in was cancelled".into()),
        ),
    }
}

async fn reply(stream: &mut TcpStream, status: u16, text: &str) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>Thingy</title>\
         <body style=\"font:16px -apple-system,sans-serif;padding:48px\">{text}</body>"
    );
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

#[cfg(test)]
#[path = "../tests/settings_apps.rs"]
mod tests;
