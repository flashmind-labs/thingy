//! The Apps page's commands: connecting apps and MCP servers, and what
//! Thingy may do in each. The work is the core's (`settings::apps`).

use crate::{bar, error::Result, thingy::Service};
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};
use thingy_desktop_core::{
    events::{CoreEvent, Events},
    settings::apps::{McpLink, mcp_link},
    thingy::Thingy,
};
use thingy_proto::{
    AppAccount, DisconnectApp, ListAppAccounts, ListMcpServers, ListMcpTools, McpServer, McpTools,
    RemoveAppAccount, RemoveMcpServer, SecretText, SetMcpTool,
};

use thingy_desktop_core::settings::apps::{AppView, Kind, PermissionsView, SignIn, ToolsView};

#[tauri::command]
pub async fn list_apps(thingy: Service<'_>) -> Result<Vec<AppView>> {
    thingy.list_apps().await
}

/// Opens the app's sign-in page. A Composio app returns at once and shows
/// as connected once the page is done; Fastmail returns when the browser
/// comes back, connected. `add` signs in another Fastmail account instead
/// of reconnecting the first.
#[tauri::command]
pub async fn connect_app(
    sign_in: State<'_, SignIn>,
    slug: String,
    kind: Kind,
    add: Option<bool>,
) -> Result<()> {
    sign_in.connect(slug, kind, add.unwrap_or(false)).await
}

/// Stops waiting for a browser sign-in.
#[tauri::command]
pub fn cancel_app_sign_in(sign_in: State<'_, SignIn>) {
    sign_in.cancel();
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
    thingy.app_permissions(slug).await
}

/// Every tool of an app, an added server (by id) or this Mac (`mac`).
#[tauri::command]
pub async fn app_tools(thingy: Service<'_>, slug: String) -> Result<ToolsView> {
    thingy.app_tools(slug).await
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
    thingy.set_app_permissions(slug, &level, allowed).await
}

#[tauri::command]
pub async fn list_mcp_servers(thingy: Service<'_>) -> Result<Vec<McpServer>> {
    thingy.call(ListMcpServers {}).await
}

/// Adds a server by its URL, with the bearer `token` the server gave, if
/// any. One that needs a sign-in opens it in the browser and comes back not
/// connected yet; the browser coming back to this Mac finishes it, as
/// `signed_in` tells.
#[tauri::command]
pub async fn add_mcp_server(
    app: AppHandle,
    sign_in: State<'_, SignIn>,
    name: String,
    url: String,
    token: Option<String>,
) -> Result<McpServer> {
    let token = token
        .filter(|token| !token.trim().is_empty())
        .map(SecretText::new);
    sign_in
        .add_mcp_server(name, url, token, signed_in(app))
        .await
}

/// Connects server `id` again, signing in again when it has to.
#[tauri::command]
pub async fn connect_mcp_server(
    app: AppHandle,
    sign_in: State<'_, SignIn>,
    id: String,
) -> Result<McpServer> {
    sign_in.connect_mcp_server(id, signed_in(app)).await
}

/// Once an MCP sign-in ends, Apps opens and the bar hears `mcp-signed-in`
/// with `null`, or why it failed.
fn signed_in(app: AppHandle) -> impl FnOnce(Option<String>) + Send + 'static {
    move |failed| {
        bar::show(&app, Some("apps"));
        app.state::<Events>().send(CoreEvent::McpSignedIn(failed));
    }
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

/// Takes a `thingy://` link macOS opened Thingy with. An MCP sign-in an
/// older app started goes to the server, then ends as `signed_in` tells.
pub fn open_link(app: &AppHandle, url: &str) {
    if url.starts_with(crate::thingy::assistant::LINK) {
        return crate::thingy::assistant::open_link(app, url);
    }

    let callback = match mcp_link(url) {
        None => return,
        Some(McpLink::Cancelled) => {
            bar::show(app, Some("apps"));
            return;
        }
        Some(McpLink::Finish(callback)) => callback,
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let thingy = app.state::<Arc<Thingy>>().inner().clone();
        let failed = thingy.finish_mcp_sign_in(callback).await.err();
        signed_in(app)(failed.map(|e| e.to_string()));
    });
}
