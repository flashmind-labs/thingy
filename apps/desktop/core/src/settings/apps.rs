//! The apps Thingy can use: connecting them, and what Thingy may do in each.
//!
//! Composio apps sign in on a web page the server hands out, and the bar
//! looks again until the app shows as connected. Fastmail only redirects to
//! `http://localhost`, so this Mac listens there for the one-time code and
//! passes it to the server, which keeps the tokens.
//!
//! MCP servers the user adds by URL sign in through the web page at
//! `mcp_callback_url()`, which hands the code to `thingy://oauth`; the app
//! passes that link in (`mcp_link`) and its code on to the server.

use crate::{
    desktop,
    error::{DesktopError, Result},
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
    AddAppAccount, AddMcpServer, AppIntegration, AppKind, AppPermissions, AppTools, ConnectApp,
    ConnectLink, ConnectMcpServer, FinishAppAuth, FinishMcpAuth, GetAppPermissions, GetAppTools,
    ListApps, McpCallback, McpConnect, McpServer, PermissionLevel, SetAppPermissions, StartAppAuth,
    ToolKind, mcp_callback,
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
    pub slug: String,
    pub name: String,
    pub description: String,
    pub logo_url: Option<String>,
    pub connected: bool,
    /// False when the server lacks what the app needs to connect.
    pub configured: bool,
    pub kind: Kind,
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

/// Browser sign-ins to apps: one at a time, so Cancel can stop its
/// listener. Clones share the one under way.
#[derive(Clone)]
pub struct SignIn {
    thingy: Arc<Thingy>,
    events: Events,
    task: Arc<Mutex<Option<AbortHandle>>>,
}

impl SignIn {
    pub fn new(thingy: Arc<Thingy>, events: Events) -> Self {
        Self {
            thingy,
            events,
            task: Arc::default(),
        }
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

        self.sign_in(slug, add).await
    }

    /// Stops waiting for a browser sign-in.
    pub fn cancel(&self) {
        self.replace(None);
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
        self.replace(Some(task.abort_handle()));

        match task.await {
            Ok(done) => done,
            Err(e) if e.is_cancelled() => Err(DesktopError::BadRequest("cancelled".into())),
            Err(e) => Err(anyhow::Error::from(e).into()),
        }
    }

    /// Stops the sign-in under way, if any, and keeps `task` instead.
    fn replace(&self, task: Option<AbortHandle>) {
        let mut slot = self.task.lock().unwrap_or_else(|e| e.into_inner());

        if let Some(old) = slot.take() {
            old.abort();
        }
        *slot = task;
    }
}

impl Thingy {
    pub async fn list_apps(&self) -> Result<Vec<AppView>> {
        let apps = self.call(ListApps {}).await?;
        Ok(apps.into_iter().map(AppView::from).collect())
    }

    pub async fn app_permissions(&self, slug: String) -> Result<PermissionsView> {
        Ok(self.call(GetAppPermissions { slug }).await?.into())
    }

    /// Every tool of an app, an added server (by id) or this Mac (`mac`).
    pub async fn app_tools(&self, slug: String) -> Result<ToolsView> {
        Ok(self.call(GetAppTools { slug }).await?.into())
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

    /// Adds a server by its URL. One that needs a sign-in opens it in the
    /// browser and comes back not connected yet; the link back finishes it.
    pub async fn add_mcp_server(&self, name: String, url: String) -> Result<McpServer> {
        open_sign_in(self.call(AddMcpServer { name, url }).await?)
    }

    /// Connects server `id` again, signing in again when it has to.
    pub async fn connect_mcp_server(&self, id: String) -> Result<McpServer> {
        open_sign_in(self.call(ConnectMcpServer { id }).await?)
    }

    /// Passes an MCP sign-in's code to the server. None when it connected,
    /// or why it did not.
    pub async fn finish_mcp_sign_in(&self, callback: McpCallback) -> Option<String> {
        let McpCallback {
            code,
            state,
            issuer,
        } = callback;
        let finished = self
            .call(FinishMcpAuth {
                code,
                state,
                issuer,
            })
            .await;
        finished.err().map(|e| e.to_string())
    }
}

fn open_sign_in(connect: McpConnect) -> Result<McpServer> {
    if let Some(url) = connect.auth_url {
        open_url(&url)?;
    }

    Ok(connect.server)
}

/// What a `thingy://oauth` link brings back from an MCP sign-in.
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
    open_url(&url)?;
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
