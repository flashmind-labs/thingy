//! Agents can list custom MCP servers. Adding, removing and changing a proxy
//! require approval each time and are unavailable on turns from untrusted text.
//! Approval cards omit credentials. Setting an icon changes only how a server looks, so it
//! does not ask, but untrusted text cannot do it either. Deploying a server the agent wrote asks
//! when it is new or gets another secret; a fix to its code does not.

use super::{SIGN_IN_WAIT, keep_alive};
use crate::{
    account::user::User,
    app::desktop::{MacError, ask_once},
    apps::{
        custom_mcp::{
            Transport, icon, tool_name,
            transport::{Computer, checked_proxy, proxy_label},
        },
        permissions::{self, ApprovalPayload, Approved},
        telegram::is_telegram,
    },
    protocol::{
        ApiError, Approval, ApprovalField, McpAuth, McpAuthInfo, McpComputer, McpPlace, McpProcess,
        McpSecretPair, McpServer, McpTransport, McpTransportInfo, SecretText,
        desktop::{Reply, Request},
    },
    vault::SecretName,
};
use anyhow::Result;
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use iroh::endpoint::Connection;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;

pub(crate) const ADD: &str = "mcp_add";
pub(crate) const LIST: &str = "mcp_list";
pub(crate) const SET_PROXY: &str = "mcp_set_proxy";
pub(crate) const SET_ICON: &str = "mcp_set_icon";
pub(crate) const REMOVE: &str = "mcp_remove";
pub(crate) const DEPLOY: &str = "mcp_deploy";
pub(crate) const LOGS: &str = "mcp_logs";
pub(crate) const SET_COMPUTER: &str = "mcp_set_computer";
pub(crate) const RESTART: &str = "mcp_restart";
/// Every tool here. In upper case some read as an added server's tool, such as `ICON` of a
/// server called "set".
pub(crate) const NAMES: [&str; 9] = [
    ADD,
    LIST,
    SET_PROXY,
    SET_ICON,
    REMOVE,
    DEPLOY,
    LOGS,
    SET_COMPUTER,
    RESTART,
];

/// The cards' app and actions. The desktop offers only Allow and Deny for
/// installations, removals and proxy changes.
pub(crate) const APP_NAME: &str = "MCP servers";
pub(crate) const ADD_ACTION: &str = "install an MCP server";
pub(crate) const DEPLOY_ACTION: &str = "run an MCP server it wrote";
pub(crate) const REMOVE_ACTION: &str = "remove an MCP server";

/// Why a turn on untrusted text cannot change the user's servers.
const UNTRUSTED: &str = "Not done: this turn started from text that came in from outside, such \
     as an email, so it cannot add, deploy, move, restart or remove MCP servers or change their proxies or icons. Tell the user they can ask for it \
     themselves.";

pub(crate) struct AddMcpServerTool {
    pub(crate) user: Arc<User>,
    /// The user's Mac, when one is linked now, which opens the server's sign-in.
    pub(crate) desktop: Option<Connection>,
    /// The call the user just allowed, which adds.
    pub(crate) approved: Approved,
    /// The turn started from untrusted text, so it never adds.
    pub(crate) untrusted: bool,
}

pub(crate) struct ListMcpServersTool {
    pub(crate) user: Arc<User>,
}

pub(crate) struct RemoveMcpServerTool {
    pub(crate) user: Arc<User>,
    pub(crate) approved: Approved,
    pub(crate) untrusted: bool,
}

/// What the model passes to `mcp_add`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AddArgs {
    proxy: Option<SecretText>,
    name: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    auth: Option<String>,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    headers: Map<String, Value>,
    #[serde(default)]
    user: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: Map<String, Value>,
    #[serde(default)]
    secrets: Vec<String>,
    #[serde(default)]
    runs_on: Option<String>,
    /// The name of the user's computer it runs on.
    #[serde(default)]
    computer: Option<String>,
}

impl AddArgs {
    /// The transport the arguments describe, or why they describe none.
    pub(crate) fn transport(&self) -> Result<McpTransport, String> {
        let pairs = |map: &Map<String, Value>| -> Vec<McpSecretPair> {
            map.iter()
                .map(|(name, value)| McpSecretPair {
                    name: name.clone(),
                    value: SecretText::new(match value {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    }),
                })
                .collect()
        };
        let secret = |text: &Option<String>| SecretText::new(text.clone().unwrap_or_default());

        match (&self.url, &self.command) {
            (Some(_), Some(_)) => Err("give either a url or a command, not both.".to_owned()),
            (None, None) => Err("give the server's url, or the command that starts it.".to_owned()),
            (Some(url), None) => {
                let auth = match self.auth.as_deref().unwrap_or("none") {
                    "none" => McpAuth::None,
                    "oauth" => McpAuth::OAuth,
                    "bearer" => McpAuth::Bearer {
                        token: secret(&self.token),
                    },
                    "headers" => McpAuth::Headers {
                        headers: pairs(&self.headers),
                    },
                    "basic" => McpAuth::Basic {
                        user: self.user.clone().unwrap_or_default(),
                        password: secret(&self.password),
                    },
                    other => {
                        return Err(format!(
                            "{other:?} is not a sign-in method: use none, oauth, bearer, headers \
                             or basic."
                        ));
                    }
                };
                if let Some(proxy) = &self.proxy {
                    return Ok(McpTransport::ProxiedHttp {
                        url: url.clone(),
                        auth,
                        proxy: proxy.clone(),
                    });
                }
                Ok(McpTransport::Http {
                    url: url.clone(),
                    auth,
                })
            }
            (None, Some(_)) if self.proxy.is_some() => {
                Err("Only HTTP servers support proxies.".into())
            }
            (None, Some(command)) => {
                let place = match self.runs_on.as_deref().unwrap_or("mac") {
                    "mac" => McpPlace::Mac,
                    "server" => McpPlace::Server,
                    other => {
                        return Err(format!("{other:?} is not a place: use mac or server."));
                    }
                };
                if !self.secrets.is_empty() {
                    return Ok(McpTransport::StdioWithSecrets {
                        command: command.clone(),
                        args: self.args.clone(),
                        env: pairs(&self.env),
                        secrets: self.secrets.clone(),
                        place,
                        computer: None,
                    });
                }
                Ok(McpTransport::Stdio {
                    command: command.clone(),
                    args: self.args.clone(),
                    env: pairs(&self.env),
                    place,
                    computer: None,
                })
            }
        }
    }
}

/// What the card shows of a server to add: everything but secrets.
pub(crate) fn add_card(name: &str, transport: &Transport, given: &str) -> Approval {
    let field = |label: &str, value: String| ApprovalField {
        label: label.to_owned(),
        value,
        item: None,
        email: None,
    };
    let mut fields = vec![field("Name", name.to_owned())];

    match transport.info() {
        McpTransportInfo::Http { auth, proxy, .. } => {
            fields.push(field("URL", permissions::shown_text(given)));
            fields.push(field("Sign-in", auth_label(&auth)));
            if let Some(proxy) = proxy {
                fields.push(field("Proxy", proxy));
            }
        }
        McpTransportInfo::Stdio {
            env,
            secrets,
            place: where_,
            computer,
            ..
        } => {
            fields.push(field("Runs", given.to_owned()));
            fields.push(field("Where", where_label(where_, computer.as_ref())));

            if !env.is_empty() {
                fields.push(field("Environment", env.join(", ")));
            }

            if !secrets.is_empty() {
                fields.push(field(
                    "Gets your secrets",
                    format!("{} (the real values)", secrets.join(", ")),
                ));
            }
        }
        McpTransportInfo::Unknown => {}
    }

    Approval {
        app: APP_NAME.to_owned(),
        action: ADD_ACTION.to_owned(),
        fields,
        arguments: String::new(),
    }
}

fn auth_label(auth: &McpAuthInfo) -> String {
    match auth {
        McpAuthInfo::None => "None, or the server's own sign-in if it asks".to_owned(),
        McpAuthInfo::OAuth => "The server's own sign-in, in the browser".to_owned(),
        McpAuthInfo::Bearer => "A bearer token".to_owned(),
        McpAuthInfo::Headers { names } => format!("Headers: {}", names.join(", ")),
        McpAuthInfo::Basic { user } => format!("Basic, as {user}"),
        McpAuthInfo::Unknown => "Another method".to_owned(),
    }
}

/// Where a server runs, with the name of the user's computer it keeps to.
fn where_label(place: McpPlace, computer: Option<&McpComputer>) -> String {
    match computer {
        Some(computer) => format!("On {}", computer.name),
        None => place_label(place).to_owned(),
    }
}

/// The user's computer called `name`, or their only one without a name; `None` when they have
/// none. With several, the agent has to say which: the one picked now could differ from the one
/// the user saw on the card.
async fn computer_called(user: &User, name: Option<&str>) -> Result<Option<Computer>, String> {
    let mut computers = user.computers().await.map_err(|error| said(&error))?;
    let names = computers
        .iter()
        .map(|computer| computer.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");

    if let Some(name) = name {
        computers.retain(|computer| computer.name.trim().eq_ignore_ascii_case(name.trim()));

        if computers.is_empty() {
            return Err(format!(
                "the user has no computer called {name}. Their computers: {names}."
            ));
        }
    }

    if computers.len() > 1 {
        return Err(match name {
            Some(name) => format!(
                "the user has more than one computer called {name}. They can pick one in \
                 Settings > Apps."
            ),
            None => format!("say which computer it runs on, with computer: {names}."),
        });
    }

    Ok(computers.pop())
}

fn place_label(place: McpPlace) -> &'static str {
    match place {
        McpPlace::Mac => "On the user's Mac",
        McpPlace::Server => "On the Thingy server",
        McpPlace::Unknown => "Somewhere unknown",
    }
}

#[async_trait]
impl Tool for AddMcpServerTool {
    fn name(&self) -> &str {
        ADD
    }

    fn description(&self) -> &str {
        "Add an MCP server to the user's apps, so its tools are yours from their next message. \
         Use it when the user asks for a server, or when a well-known MCP server would do what \
         they ask and they agree to add it. Give a url for a remote server (Streamable HTTP), \
         and leave auth out: Thingy finds out whether the server has a sign-in. Give auth only when \
         the user or the server's documentation says so: none, oauth, bearer (token), \
         headers (name to value, such as X-API-Key) or basic (user and password). Or give the \
         command and args that start a stdio server, such as npx with [\"-y\", \
         \"@modelcontextprotocol/server-filesystem\", \"~/Documents\"], with env for its \
         variables, secrets for the user's saved secrets (for a server that takes credentials \
         only as arguments, start it through a small wrapper that reads those variables), and runs_on: mac (the user's computer, the default, which it then keeps to) or server. The user sees \
         everything but the secrets and allows it first. When the server needs a sign-in, it \
         opens on their Mac and this waits until they are done, up to a few minutes. Add the \
         same server again to open a sign-in they did not finish. Only use credentials the user \
         gave you in this chat."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "A short name, such as Notion."},
                "url": {"type": "string", "description": "The server's http or https URL."},
                "proxy": {"type":"string","minLength":1,"maxLength":8192,"description":"Optional HTTP, HTTPS or SOCKS5h proxy URL for a non-OAuth HTTP server."},
                "auth": {
                    "type": "string",
                    "enum": ["none", "oauth", "bearer", "headers", "basic"],
                    "description": "How to sign in to a url server. Left out, Thingy finds out."
                },
                "token": {"type": "string", "description": "The bearer token."},
                "headers": {
                    "type": "object",
                    "additionalProperties": {"type": "string"},
                    "description": "Header names to values, for auth headers."
                },
                "user": {"type": "string", "description": "The basic sign-in user."},
                "password": {"type": "string", "description": "The basic sign-in password."},
                "command": {"type": "string", "description": "The program that starts a stdio server, such as npx."},
                "args": {"type": "array", "items": {"type": "string"}, "description": "Its arguments."},
                "env": {
                    "type": "object",
                    "additionalProperties": {"type": "string"},
                    "description": "Environment variables for a stdio server."
                },
                "secrets": {
                    "type": "array",
                    "items": {"type": "string"},
                    "maxItems": 32,
                    "description": "Names of the user's saved secrets a stdio server needs, such as GITHUB_TOKEN. It gets each as the environment variable of that name, after the user allows it. Use this, not env, for a saved secret."
                },
                "runs_on": {
                    "type": "string",
                    "enum": ["mac", "server"],
                    "description": "Where a stdio server runs; mac when not given."
                },
                "computer": {"type": "string", "minLength": 1, "maxLength": 200, "description": "The name of the user's computer a stdio server on mac runs on, as mcp_list gives it. Needed when they have several."}
            },
            "required": ["name"],
            "additionalProperties": false
        })
    }

    /// Starting a stdio server may fetch its package first, and a sign-in waits for the user.
    fn timeout_secs(&self) -> Option<u64> {
        Some(150 + SIGN_IN_WAIT.as_secs())
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("name").and_then(Value::as_str) {
            Some(name) => format!("Adding the MCP server {name}"),
            None => "Adding an MCP server".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;

        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: AddArgs = match ctx.parse_args(ADD) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };
        let transport = match args.transport() {
            Ok(transport) => transport,
            Err(reason) => return Ok(ToolResult::failure(id, format!("Not added: {reason}"))),
        };
        let transport = match on_computer(&self.user, transport, args.computer.as_deref()).await {
            Ok(transport) => transport,
            Err(reason) => return Ok(ToolResult::failure(id, format!("Not added: {reason}"))),
        };
        let (checked, given) = match self.user.checked_transport(transport.clone()).await {
            Ok(checked) => checked,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Not added: {}", said(&error)),
                ));
            }
        };

        // Before the card: the user should not allow what cannot work.
        if let Transport::Stdio(stdio) = &checked
            && let Err(error) = self.user.check_secrets(&stdio.secrets).await
        {
            return Ok(ToolResult::failure(
                id,
                format!("Not added: {}", said(&error)),
            ));
        }

        if self.approved.take(self.name(), id, &ctx.args).is_none() {
            let approval = add_card(args.name.trim(), &checked, &given);
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload { approval }),
            ));
        }

        let unfinished = self.user.unfinished_mcp(&args.name, &transport).await;
        let added_now = match unfinished {
            Ok(Some(server)) => Ok(McpServer {
                sign_in: true,
                ..server
            }),
            Ok(None) => self
                .user
                .add_mcp(&args.name, transport, None)
                .await
                .map(|connect| connect.server),
            Err(error) => Err(error),
        };

        Ok(match added_now {
            Ok(server) if server.sign_in => self.sign_in(&ctx, &server).await,
            Ok(server) => ToolResult::success(id, added(&server)),
            Err(error) => ToolResult::failure(
                id,
                format!("Not added: {} Tell the user in one line.", said(&error)),
            ),
        })
    }
}

impl AddMcpServerTool {
    /// Has the Mac run the sign-in of `server`, which was just added, and waits for it. Without
    /// a Mac that can, the result hands out a link.
    async fn sign_in(&self, ctx: &ToolContext<'_>, server: &McpServer) -> ToolResult {
        let id = ctx.tool_call_id;
        let name = &server.name;
        let Some(desktop) = &self.desktop else {
            return self.sign_in_link(id, server).await;
        };
        let request = Request::ConnectApp {
            slug: server.id.clone(),
            add: false,
        };
        let asked = ask_once(desktop, &request, SIGN_IN_WAIT);
        let why = match keep_alive(ctx, "Waiting for the sign-in", asked).await {
            Ok(Reply::Done { .. }) => match self.user.list_custom_mcp().await {
                Ok(servers) => match servers.iter().find(|listed| listed.id == server.id) {
                    Some(server) => return ToolResult::success(id, added(server)),
                    None => "it was removed".to_owned(),
                },
                Err(error) => said(&error),
            },
            // An app from before this knows no added server by that name, so no sign-in began.
            Ok(Reply::Failed { .. }) | Err(MacError::Lost(_))
                if !self.user.mcp_signing_in(&server.id) =>
            {
                return self.sign_in_link(id, server).await;
            }
            Ok(Reply::Failed { reason, .. }) => reason,
            Ok(reply) => format!("the Mac gave an unexpected answer: {reply:?}"),
            Err(MacError::Stopped) => "the user stopped Thingy on their Mac".to_owned(),
            Err(MacError::Lost(why)) => why,
        };

        // It worked in part before the sign-in was asked for, so it goes back to that.
        if server.connected
            && let Ok(connect) = self
                .user
                .set_custom_mcp_auth(&server.id, McpAuth::None, None)
                .await
        {
            return ToolResult::success(
                id,
                format!(
                    "The sign-in to {name} did not finish: {why}. It is connected without one, \
                     so tools that need an account fail. To sign in later, add it again with \
                     auth oauth. {}",
                    added(&connect.server)
                ),
            );
        }

        ToolResult::failure(
            id,
            format!(
                "Added {name}, but the sign-in did not finish: {why}. Tell the user in one line; \
                 add it again to open the sign-in again."
            ),
        )
    }

    /// A link the user signs in to `server` with, which their Mac opens Thingy with after.
    async fn sign_in_link(&self, id: &str, server: &McpServer) -> ToolResult {
        let name = &server.name;
        let started = self
            .user
            .set_custom_mcp_auth(&server.id, McpAuth::OAuth, None)
            .await;

        match started.map(|connect| connect.auth_url) {
            Ok(Some(url)) => ToolResult::success(
                id,
                format!(
                    "Added {name}, and it needs the user to sign in. Give them this link to open \
                     on their Mac, as a markdown link: [Sign in to {name}]({url}). Its tools are \
                     yours from the message after they signed in."
                ),
            ),
            // Some servers let only an app on the user's own computer sign in.
            Ok(None) | Err(_) => ToolResult::failure(
                id,
                format!(
                    "Added {name}, but its sign-in needs the latest Thingy app open on the user's \
                     Mac. Tell them in one line to open it there and ask again, or to press Sign \
                     in next to {name} under Settings > Apps."
                ),
            ),
        }
    }
}

/// `transport` with the computer called `name` it runs on, when it runs on one.
async fn on_computer(
    user: &User,
    mut transport: McpTransport,
    name: Option<&str>,
) -> Result<McpTransport, String> {
    match &mut transport {
        McpTransport::Stdio {
            place: McpPlace::Mac,
            computer,
            ..
        }
        | McpTransport::StdioWithSecrets {
            place: McpPlace::Mac,
            computer,
            ..
        } => {
            *computer = computer_called(user, name)
                .await?
                .map(|computer| computer.id.to_string());
        }
        _ if name.is_some() => {
            return Err("only a command that runs on mac has a computer.".to_owned());
        }
        _ => {}
    }

    Ok(transport)
}

/// What an error says to the user, without its kind.
fn said(error: &ApiError) -> String {
    match error {
        ApiError::BadRequest { message } => message.clone(),
        other => other.to_string(),
    }
}

/// What the model hears once a server connected: its tools, by the names it calls them.
fn added(server: &McpServer) -> String {
    format!(
        "Added and connected {} ({}). Its tools, yours from the user's next message: {}. \
         Tell the user in one or two lines.",
        server.name,
        server.id,
        tool_names(server)
    )
}

/// The agent's names for `server`'s tools.
fn tool_names(server: &McpServer) -> String {
    let tools: Vec<String> = server
        .tools
        .iter()
        .map(|tool| tool_name(&server.id, tool))
        .collect();

    match tools.is_empty() {
        true => "none".to_owned(),
        false => tools.join(", "),
    }
}

#[async_trait]
impl Tool for ListMcpServersTool {
    fn name(&self) -> &str {
        LIST
    }

    fn description(&self) -> &str {
        "List the MCP servers the user added: each one's id, name, how it connects, whether it \
         is ready, its tools and whether it has no icon."
    }

    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}, "additionalProperties": false})
    }

    fn humanize(&self, _args: &Value) -> String {
        "Listing MCP servers".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        let servers = match self.user.list_custom_mcp().await {
            Ok(servers) => servers,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };

        let local_servers = self.user.desktops.local_mcp_of(self.user.id());
        let mut lines: Vec<String> = match servers.is_empty() && local_servers.is_empty() {
            true => vec!["The user has added no MCP servers.".to_owned()],
            false => servers.iter().map(server_line).collect(),
        };
        for (_, local) in &local_servers {
            let tools = if local.tools.is_empty() {
                "no tools".to_owned()
            } else {
                let names: Vec<String> = local
                    .tools
                    .iter()
                    .map(|t| tool_name(&local.id, &t.name))
                    .collect();
                format!("tools: {}", names.join(", "))
            };
            lines.push(format!(
                "- {} (id {}, local on connected computer): ready, {tools}",
                local.name, local.id
            ));
        }

        match self.user.telegram_accounts().await {
            Ok(accounts) => lines.extend(accounts.iter().map(|account| {
                format!(
                    "- Telegram {} (id {}): built in; only mcp_restart takes its id",
                    account.display_label(),
                    account.name
                )
            })),
            Err(error) => log::warn!("mcp: unable to list Telegram accounts: {error:#}"),
        }

        match self.user.computers().await {
            Ok(computers) if !computers.is_empty() => {
                let names: Vec<String> = computers
                    .iter()
                    .map(|computer| match self.user.has_link(&computer.id) {
                        true => computer.name.clone(),
                        false => format!("{} (not linked now)", computer.name),
                    })
                    .collect();
                lines.push(format!("The user's computers: {}", names.join(", ")));
            }
            Ok(_) => {}
            Err(error) => log::warn!("mcp: unable to list the user's computers: {error}"),
        }

        Ok(ToolResult::success(id, lines.join("\n")))
    }
}

/// One server as `mcp_list` tells it.
fn server_line(server: &McpServer) -> String {
    let how = match &server.transport {
        Some(McpTransportInfo::Stdio {
            place,
            secrets,
            computer,
            ..
        }) => {
            let gets = if secrets.is_empty() {
                String::new()
            } else {
                format!(", with the secrets {}", secrets.join(", "))
            };
            format!(
                "runs `{}` {}{gets}",
                server.url,
                match computer {
                    Some(computer) => format!("on {}", computer.name),
                    None => place_label(*place).to_lowercase(),
                }
            )
        }
        Some(McpTransportInfo::Http { auth, proxy, .. }) => {
            format!(
                "{} with {}, proxy: {}",
                server.url,
                auth_label(auth).to_lowercase(),
                proxy.as_deref().unwrap_or("off")
            )
        }
        _ => server.url.clone(),
    };
    let state = match &server.process {
        Some(McpProcess::Running) => "running",
        Some(McpProcess::Failed { .. }) => "failed last time",
        _ if server.connected => "ready",
        _ => "needs the user to sign in under Apps",
    };
    let tools: Vec<String> = server
        .tools
        .iter()
        .map(|tool| tool_name(&server.id, tool))
        .collect();
    let mut line = format!(
        "- {} (id {}): {how}; {state}; tools: {}",
        server.name,
        server.id,
        if tools.is_empty() {
            "none".to_owned()
        } else {
            tools.join(", ")
        }
    );

    if !server.icon_url.as_deref().is_some_and(icon::loadable) {
        line.push_str("; no icon");
    }

    if let Some(McpProcess::Failed { reason }) = &server.process {
        line.push_str(&format!(" (last failure: {reason})"));
    }

    line
}

/// The most secrets one deployed server uses.
const MAX_SECRETS: usize = 20;

/// Runs a server the agent wrote in the workspace, inside this Thingy server.
pub(crate) struct DeployMcpServerTool {
    pub(crate) user: Arc<User>,
    /// The call the user just allowed, which deploys.
    pub(crate) approved: Approved,
    pub(crate) untrusted: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeployArgs {
    name: String,
    #[serde(default)]
    secrets: Option<Vec<String>>,
}

impl DeployMcpServerTool {
    /// The saved secrets `names` and what the card shows of each, or why one cannot be used.
    async fn secrets(&self, names: &[String]) -> Result<Vec<(SecretName, String)>, String> {
        let saved = self
            .user
            .saved_secrets()
            .await
            .map_err(|error| format!("The user's secrets cannot be read: {error}"))?;
        let mut picked: Vec<(SecretName, String)> = Vec::new();

        for name in names {
            let Some(row) = saved.iter().find(|row| row.name == *name) else {
                return Err(format!(
                    "There is no secret named {name}. Only the user can add one, in Thingy's \
                     Settings > Secrets, with the hosts it may go to."
                ));
            };
            let secret: SecretName = name.parse().map_err(|error| format!("{error}"))?;

            if picked
                .iter()
                .all(|(known, _)| known.as_ref() != secret.as_ref())
            {
                picked.push((secret, format!("{name} for {}", row.hosts.join(", "))));
            }
        }

        Ok(picked)
    }
}

#[async_trait]
impl Tool for DeployMcpServerTool {
    fn name(&self) -> &str {
        DEPLOY
    }

    fn description(&self) -> &str {
        "Run an MCP server you wrote, for a service that has none. Write it first as one Python \
         file at mcp/<name>/server.py in the server's workspace; the build-mcp skill has the \
         template. It runs on the Thingy server as a user of its own and stays in the user's \
         apps. Call it again after each edit: edits change nothing until then. When new code \
         does not start, the version before it runs again and you get the error. The user \
         allows a new server, and one that gets another secret; a fix does not ask."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "minLength": 1, "maxLength": 60, "description": "A short name, such as Gandi. Its folder is the name in lower case, with - for spaces: mcp/gandi."},
                "secrets": {
                    "type": "array",
                    "items": {"type": "string"},
                    "maxItems": MAX_SECRETS,
                    "description": "Names of the user's saved secrets it needs, each an environment variable in the server. Leave out to keep those it has."
                }
            },
            "required": ["name"],
            "additionalProperties": false
        })
    }

    /// The first start fetches the server's packages.
    fn timeout_secs(&self) -> Option<u64> {
        Some(240)
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("name").and_then(Value::as_str) {
            Some(name) => format!("Deploying the MCP server {name}"),
            None => "Deploying an MCP server".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;

        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: DeployArgs = match ctx.parse_args(DEPLOY) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };
        let has = match self.user.deployed_secrets(&args.name).await {
            Ok(has) => has,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Not deployed: {}", said(&error)),
                ));
            }
        };
        let names = args
            .secrets
            .unwrap_or_else(|| has.iter().flatten().map(ToString::to_string).collect());

        if names.len() > MAX_SECRETS {
            return Ok(ToolResult::failure(
                id,
                format!("Not deployed: a server uses at most {MAX_SECRETS} secrets."),
            ));
        }

        let secrets = match self.secrets(&names).await {
            Ok(secrets) => secrets,
            Err(reason) => return Ok(ToolResult::failure(id, format!("Not deployed: {reason}"))),
        };
        let allowed = has.as_ref().is_some_and(|has| {
            secrets
                .iter()
                .all(|(name, _)| has.iter().any(|known| known.as_ref() == name.as_ref()))
        });

        if !allowed && self.approved.take(self.name(), id, &ctx.args).is_none() {
            // The card comes only for something that can be deployed.
            if let Err(error) = self.user.check_mcp_source(&args.name) {
                return Ok(ToolResult::failure(
                    id,
                    format!("Not deployed: {}", said(&error)),
                ));
            }

            let shown: Vec<String> = secrets.into_iter().map(|(_, shown)| shown).collect();
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload {
                    approval: deploy_card(args.name.trim(), &shown),
                }),
            ));
        }

        let secrets = secrets.into_iter().map(|(name, _)| name).collect();

        Ok(match self.user.deploy_mcp(&args.name, secrets).await {
            Ok(server) => {
                let mut text = added(&server);

                if let Some(path) = self.user.exposed_config() {
                    text.push_str(&format!(
                        " Also tell them that every program on the Thingy server can read \
                         {path}, which holds its keys, until they run chmod 600 on that file \
                         on the host."
                    ));
                }

                ToolResult::success(id, text)
            }
            Err(error) => ToolResult::failure(
                id,
                format!(
                    "{} Fix the file and deploy it again; mcp_logs has the rest of what it wrote.",
                    said(&error)
                ),
            ),
        })
    }
}

/// The card for a server the agent wrote. Its yes lasts: the server starts again whenever a
/// tool needs it, and later fixes do not ask.
fn deploy_card(name: &str, secrets: &[String]) -> Approval {
    let field = |label: &str, value: String| ApprovalField {
        label: label.to_owned(),
        value,
        item: None,
        email: None,
    };
    let mut fields = vec![
        field("Name", name.to_owned()),
        field("Where", place_label(McpPlace::Server).to_owned()),
        field(
            "Code",
            "Written by Thingy, which may change it later".to_owned(),
        ),
    ];

    if !secrets.is_empty() {
        fields.push(field("Always uses", secrets.join("; ")));
    }

    Approval {
        app: APP_NAME.to_owned(),
        action: DEPLOY_ACTION.to_owned(),
        fields,
        arguments: String::new(),
    }
}

pub(crate) struct SetMcpComputerTool {
    pub(crate) user: Arc<User>,
    pub(crate) approved: Approved,
    pub(crate) untrusted: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ComputerArgs {
    id: String,
    computer: String,
}

#[async_trait]
impl Tool for SetMcpComputerTool {
    fn name(&self) -> &str {
        SET_COMPUTER
    }

    fn description(&self) -> &str {
        "Move an MCP server that runs on one of the user's computers to another of them. It \
         starts there now, so that computer has to be linked and have what its command needs. \
         The user allows it first."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": {"type": "string", "minLength": 1, "maxLength": 256, "description": "Server id from mcp_list."},
                "computer": {"type": "string", "minLength": 1, "maxLength": 200, "description": "The computer's name, as mcp_list gives it."}
            },
            "required": ["id", "computer"],
            "additionalProperties": false
        })
    }

    /// Starting it there may fetch its package first.
    fn timeout_secs(&self) -> Option<u64> {
        Some(150)
    }

    fn humanize(&self, _args: &Value) -> String {
        "Moving an MCP server".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;

        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: ComputerArgs = match ctx.parse_args(SET_COMPUTER) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };
        let computer = match computer_called(&self.user, Some(&args.computer)).await {
            Ok(Some(computer)) => computer,
            Ok(None) => return Ok(ToolResult::failure(id, "The user has no linked computer.")),
            Err(reason) => return Ok(ToolResult::failure(id, format!("Not moved: {reason}"))),
        };

        if self.approved.take(self.name(), id, &ctx.args).is_none() {
            let servers = match self.user.list_custom_mcp().await {
                Ok(servers) => servers,
                Err(error) => return Ok(ToolResult::failure(id, said(&error))),
            };
            let Some(server) = servers.iter().find(|server| server.id == args.id.trim()) else {
                return Ok(ToolResult::failure(
                    id,
                    "No added server has that id. Call mcp_list for the ids.",
                ));
            };
            let field = |label: &str, value: String| ApprovalField {
                label: label.to_owned(),
                value,
                item: None,
                email: None,
            };
            let approval = Approval {
                app: APP_NAME.to_owned(),
                action: "move an MCP server to another computer".to_owned(),
                fields: vec![
                    field("Name", server.name.clone()),
                    field("Runs", permissions::shown_text(&server.url)),
                    field("Where", format!("On {}", computer.name)),
                ],
                arguments: String::new(),
            };
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload { approval }),
            ));
        }

        let moved = self
            .user
            .set_mcp_computer(args.id.trim(), &computer.id.to_string())
            .await;

        Ok(match moved {
            Ok(server) => ToolResult::success(
                id,
                format!("{} runs on {} now.", server.name, computer.name),
            ),
            Err(error) => ToolResult::failure(id, format!("Not moved: {}", said(&error))),
        })
    }
}

pub(crate) struct RestartMcpServerTool {
    pub(crate) user: Arc<User>,
    pub(crate) untrusted: bool,
}

#[async_trait]
impl Tool for RestartMcpServerTool {
    fn name(&self) -> &str {
        RESTART
    }

    fn description(&self) -> &str {
        "Start an MCP server that runs a command again and read its tools again, by the id \
         mcp_list gives. It also updates Telegram, and an npx or uvx server with no version \
         pinned, when a newer version is out. Use it when the user asks for an update, or after you change the file of one you wrote on the user's \
         computer; one you deployed takes a change with mcp_deploy."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": {"type": "string", "minLength": 1, "maxLength": 256, "description": "The server's id, such as mcp_notes."}
            },
            "required": ["id"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(150)
    }

    fn humanize(&self, _args: &Value) -> String {
        "Restarting an MCP server".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;

        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: RemoveArgs = match ctx.parse_args(RESTART) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };

        let server = args.id.trim();

        if is_telegram(server) {
            return Ok(match self.user.restart_telegram(server).await {
                Ok(Some(version)) => ToolResult::success(
                    id,
                    format!(
                        "Telegram updated to {version} and runs again. New tools are yours from the user's next message."
                    ),
                ),
                Ok(None) => ToolResult::success(
                    id,
                    "Telegram runs again. It already had the newest version.",
                ),
                Err(error) => ToolResult::failure(id, said(&error)),
            });
        }

        Ok(match self.user.restart_mcp(server).await {
            Ok(server) => ToolResult::success(
                id,
                format!(
                    "{} runs again. Its tools, yours from the user's next message: {}.",
                    server.name,
                    tool_names(&server)
                ),
            ),
            Err(ApiError::NotFound {}) => ToolResult::failure(
                id,
                "No added server has that id. Call mcp_list for the ids.",
            ),
            Err(error) => ToolResult::failure(id, said(&error)),
        })
    }
}

pub(crate) struct McpServerLogsTool {
    pub(crate) user: Arc<User>,
}

#[async_trait]
impl Tool for McpServerLogsTool {
    fn name(&self) -> &str {
        LOGS
    }

    fn description(&self) -> &str {
        "Read the end of what an MCP server that runs on the Thingy server wrote to its standard \
         error, by the id mcp_list gives. Use it to find out why one you deployed fails."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": {"type": "string", "minLength": 1, "maxLength": 256, "description": "The server's id, such as mcp_gandi."}
            },
            "required": ["id"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Reading an MCP server's log".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        let args: RemoveArgs = match ctx.parse_args(LOGS) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };

        Ok(match self.user.mcp_log(args.id.trim()).await {
            Ok(Some(log)) => ToolResult::success(id, log),
            Ok(None) => ToolResult::success(
                id,
                "Nothing: it wrote nothing since Thingy last started it, or it does not run on \
                 the Thingy server.",
            ),
            Err(ApiError::NotFound {}) => ToolResult::failure(
                id,
                "No added server has that id. Call mcp_list for the ids.",
            ),
            Err(error) => ToolResult::failure(id, said(&error)),
        })
    }
}

#[derive(Deserialize)]
struct RemoveArgs {
    id: String,
}

#[async_trait]
impl Tool for RemoveMcpServerTool {
    fn name(&self) -> &str {
        REMOVE
    }

    fn description(&self) -> &str {
        "Remove an MCP server the user added, by the id mcp_list gives, with its \
         sign-in. The user allows it first."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": {"type": "string", "description": "The server's id, such as mcp_notion."}
            },
            "required": ["id"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Removing an MCP server".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;

        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: RemoveArgs = match ctx.parse_args(REMOVE) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };
        let servers = match self.user.list_custom_mcp().await {
            Ok(servers) => servers,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };
        let Some(server) = servers.iter().find(|server| server.id == args.id.trim()) else {
            return Ok(ToolResult::failure(
                id,
                "No added server has that id. Call mcp_list for the ids.",
            ));
        };

        if self.approved.take(self.name(), id, &ctx.args).is_none() {
            let field = |label: &str, value: String| ApprovalField {
                label: label.to_owned(),
                value,
                item: None,
                email: None,
            };
            let approval = Approval {
                app: APP_NAME.to_owned(),
                action: REMOVE_ACTION.to_owned(),
                fields: vec![
                    field("Name", server.name.clone()),
                    field("Connects to", permissions::shown_text(&server.url)),
                ],
                arguments: String::new(),
            };
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload { approval }),
            ));
        }

        Ok(match self.user.remove_custom_mcp(&server.id).await {
            Ok(()) => ToolResult::success(
                id,
                format!(
                    "Removed {}. Its tools are gone from the user's next message.",
                    server.name
                ),
            ),
            Err(error) => ToolResult::failure(id, format!("Not removed: {}", said(&error))),
        })
    }
}

pub(crate) struct SetMcpProxyTool {
    pub(crate) user: Arc<User>,
    pub(crate) approved: Approved,
    pub(crate) untrusted: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProxyArgs {
    id: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    proxy: Option<SecretText>,
}

#[async_trait]
impl Tool for SetMcpProxyTool {
    fn name(&self) -> &str {
        SET_PROXY
    }

    fn description(&self) -> &str {
        "Set or replace a custom HTTP MCP server's proxy, or pass null to remove it. Requires user approval. OAuth is unsupported."
    }

    fn parameters(&self) -> Value {
        json!({
            "type":"object",
            "properties":{
                "id":{"type":"string","minLength":1,"maxLength":256,"description":"Server id from mcp_list."},
                "proxy":{"type":["string","null"],"minLength":1,"maxLength":8192,"description":"HTTP, HTTPS or SOCKS5h proxy URL, or null for a direct connection."}
            },
            "required":["id","proxy"],
            "additionalProperties":false
        })
    }

    fn humanize(&self, _: &Value) -> String {
        "Changing an MCP proxy".into()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: ProxyArgs = match ctx.parse_args(self.name()) {
            Ok(args) => args,
            Err(_) => {
                return Ok(ToolResult::failure(
                    id,
                    "Give the server id and a proxy URL or null.",
                ));
            }
        };
        if args.id.is_empty() || args.id.len() > 256 {
            return Ok(ToolResult::failure(id, "Use an id from mcp_list."));
        }

        let label = match args.proxy.as_ref().map(checked_proxy).transpose() {
            Ok(Some(value)) => proxy_label(&value),
            Ok(None) => "Direct connection".to_owned(),
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };

        if self.approved.take(self.name(), id, &ctx.args).is_none() {
            let servers = match self.user.list_custom_mcp().await {
                Ok(servers) => servers,
                Err(error) => return Ok(ToolResult::failure(id, said(&error))),
            };
            let Some(server) = servers.iter().find(|s| s.id == args.id) else {
                return Ok(ToolResult::failure(id, "Use an id from mcp_list."));
            };
            let Some(McpTransportInfo::Http { auth, proxy, .. }) = &server.transport else {
                return Ok(ToolResult::failure(
                    id,
                    "Only HTTP servers support proxies.",
                ));
            };
            if server.sign_in
                || matches!(auth, McpAuthInfo::OAuth)
                || crate::apps::custom_mcp::proxy_key(&args.id).is_some()
            {
                return Ok(ToolResult::failure(
                    id,
                    "OAuth and administrator-managed proxies cannot be changed here.",
                ));
            }

            let field = |label: &str, value: String| ApprovalField {
                label: label.into(),
                value,
                item: None,
                email: None,
            };
            let approval = Approval {
                app: APP_NAME.into(),
                action: "change an MCP proxy".into(),
                fields: vec![
                    field("Name", server.name.clone()),
                    field("Connects to", permissions::shown_text(&server.url)),
                    field(
                        "Current proxy",
                        proxy.clone().unwrap_or_else(|| "Off".into()),
                    ),
                    field("New route", label),
                ],
                arguments: String::new(),
            };
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload { approval }),
            ));
        }

        Ok(
            match self.user.set_custom_mcp_proxy(&args.id, args.proxy).await {
                Ok(server) => {
                    ToolResult::success(id, format!("Reconnected {}. Route: {label}", server.name))
                }
                Err(error) => ToolResult::failure(id, said(&error)),
            },
        )
    }
}

pub(crate) struct SetMcpServerIconTool {
    pub(crate) user: Arc<User>,
    /// The turn started from untrusted text, whose URL the app would load on every look.
    pub(crate) untrusted: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IconArgs {
    id: String,
    icon_url: String,
    #[serde(default)]
    replace: bool,
}

#[async_trait]
impl Tool for SetMcpServerIconTool {
    fn name(&self) -> &str {
        SET_ICON
    }

    fn description(&self) -> &str {
        "Set the icon the app shows for an MCP server the user added, when mcp_list \
         says it has none or the user says it looks wrong. Give the https URL of the image \
         itself, square if possible, from the product's own site: find it first, do not guess. \
         An icon that loads stays unless replace is true."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": {"type": "string", "minLength": 1, "maxLength": 256, "description": "Server id from mcp_list."},
                "icon_url": {"type": "string", "minLength": 1, "maxLength": 2048, "description": "The https URL of a PNG, SVG, ICO, WebP, JPEG or GIF image."},
                "replace": {"type": "boolean", "description": "Replace an icon that loads; only when the user asks for another."}
            },
            "required": ["id", "icon_url"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Setting an MCP server's icon".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;

        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: IconArgs = match ctx.parse_args(SET_ICON) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };
        let set = self
            .user
            .set_custom_mcp_icon(args.id.trim(), &args.icon_url, args.replace)
            .await;

        Ok(match set {
            Ok(name) => ToolResult::success(id, format!("{name} has its icon now.")),
            Err(ApiError::NotFound {}) => ToolResult::failure(
                id,
                "No added server has that id. Call mcp_list for the ids.",
            ),
            Err(error) => ToolResult::failure(id, format!("Icon not set: {}", said(&error))),
        })
    }
}
