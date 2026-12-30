//! The Apps page's commands: connecting apps and MCP servers, and what
//! Thingy may do in each. The work is the core's (`settings::apps`).

use crate::{
    bar, center,
    desktop::DesktopLink,
    error::{DesktopError, Result},
    thingy::Service,
};
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};
use thingy_desktop_core::{
    desktop::LocalMcp,
    events::{CoreEvent, Events},
    settings::apps::{McpLink, mcp_link},
    thingy::Thingy,
};
use thingy_proto::{
    AppAccount, ComposioIntegration, CreateRayfishNetwork, DisconnectApp, GetOnePassword,
    InviteToRayfishNetwork, JoinRayfishNetwork, KitesurfState, LeaveRayfishNetwork,
    ListAppAccounts, ListMcpServers, ListMcpTools, McpAuth, McpSecretPair, McpServer, McpTools,
    McpTransport, OnePasswordState, RayfishInvite, RayfishState, RefreshOnePassword,
    RemoveAppAccount, RemoveMcpServer, RenameMcpServer, SecretText, SetMcpComputer, SetMcpProxy,
    SetMcpTool, SetOnePassword, SignInTailscale, SignOutTailscale, TailscaleState,
    TelegramAuthStep, UseRayfishForMcp, UseTailscaleForMcp, desktop::is_local_mcp,
};
use url::Url;

use thingy_desktop_core::settings::apps::{AppView, Kind, PermissionsView, SignIn, ToolsView};

#[tauri::command]
pub async fn list_apps(thingy: Service<'_>) -> Result<Vec<AppView>> {
    thingy.list_apps().await
}

#[tauri::command]
pub async fn search_apps(thingy: Service<'_>, query: String) -> Result<Vec<AppView>> {
    thingy.search_apps(query).await
}

#[tauri::command]
pub async fn get_composio_integration(thingy: Service<'_>) -> Result<ComposioIntegration> {
    thingy.composio_integration().await
}

#[tauri::command]
pub async fn set_composio_integration(
    thingy: Service<'_>,
    api_key: Option<String>,
) -> Result<ComposioIntegration> {
    thingy.set_composio_integration(api_key).await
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
pub async fn start_telegram_auth(
    thingy: Service<'_>,
    phone: String,
    add: Option<bool>,
) -> Result<TelegramAuthStep> {
    thingy
        .start_telegram_auth(phone, add.unwrap_or(false))
        .await
}

#[tauri::command]
pub async fn submit_telegram_code(
    thingy: Service<'_>,
    account_id: String,
    code: String,
) -> Result<TelegramAuthStep> {
    thingy.submit_telegram_code(account_id, code).await
}

#[tauri::command]
pub async fn submit_telegram_password(
    thingy: Service<'_>,
    account_id: String,
    password: String,
) -> Result<TelegramAuthStep> {
    thingy.submit_telegram_password(account_id, password).await
}

#[tauri::command]
pub async fn app_permissions(
    thingy: Service<'_>,
    local_mcp: State<'_, LocalMcp>,
    slug: String,
) -> Result<PermissionsView> {
    if is_local_mcp(&slug) {
        return local_mcp.app_permissions(&slug);
    }
    thingy.app_permissions(slug).await
}

/// Every tool of an app, an added server (by id) or this Mac (`mac`).
#[tauri::command]
pub async fn app_tools(
    thingy: Service<'_>,
    local_mcp: State<'_, LocalMcp>,
    slug: String,
) -> Result<ToolsView> {
    if is_local_mcp(&slug) {
        return local_mcp.app_tools(&slug);
    }
    thingy.app_tools(slug).await
}

/// Re-fetches the tool list for an app, bypassing server caches.
#[tauri::command]
pub async fn refresh_app_tools(
    app: AppHandle,
    thingy: Service<'_>,
    local_mcp: State<'_, LocalMcp>,
    slug: String,
) -> Result<ToolsView> {
    if is_local_mcp(&slug) {
        let _ = local_mcp.reconnect(&slug, None).await?;
        sync_link(&app);
        return local_mcp.app_tools(&slug);
    }
    thingy.refresh_app_tools(slug).await
}

/// `level` is `ask`, `allow` or `read`; `allowed` names the actions that
/// skip asking under `ask`.
#[tauri::command]
pub async fn set_app_permissions(
    app: AppHandle,
    thingy: Service<'_>,
    local_mcp: State<'_, LocalMcp>,
    slug: String,
    level: String,
    allowed: Vec<String>,
) -> Result<()> {
    if is_local_mcp(&slug) {
        local_mcp.set_permissions(&slug, &level, allowed)?;
        sync_link(&app);
        return Ok(());
    }
    thingy.set_app_permissions(slug, &level, allowed).await
}

#[tauri::command]
pub async fn list_mcp_servers(
    thingy: Service<'_>,
    local_mcp: State<'_, LocalMcp>,
) -> Result<Vec<McpServer>> {
    let local = local_mcp.list();
    match thingy.call(ListMcpServers {}).await {
        Ok(mut remote) => {
            remote.extend(local);
            Ok(remote)
        }
        Err(error) if !local.is_empty() => {
            log::debug!("listing remote MCP servers failed, showing local ones: {error}");
            Ok(local)
        }
        Err(error) => Err(error),
    }
}

/// Adds a server reached over `transport`: a URL with its sign-in, or a
/// command this Mac or the server runs. One that needs a sign-in opens it
/// in the browser and comes back not connected yet; the browser coming
/// back to this Mac finishes it, as `signed_in` tells.
#[tauri::command]
pub async fn add_mcp_server_with(
    app: AppHandle,
    sign_in: State<'_, SignIn>,
    name: String,
    transport: McpTransport,
) -> Result<McpServer> {
    sign_in
        .add_mcp_server_with(name, tidy_transport(transport), signed_in(app))
        .await
}

/// Adds a local MCP server kept only on this computer (`local_mcp.json`).
#[tauri::command]
pub async fn add_local_mcp_server(
    app: AppHandle,
    sign_in: State<'_, SignIn>,
    name: String,
    transport: McpTransport,
) -> Result<McpServer> {
    let server = sign_in
        .add_local_mcp_server(name, tidy_transport(transport), signed_in(app.clone()))
        .await?;
    sync_link(&app);
    Ok(server)
}

/// Changes how Thingy signs in to server `id`, then connects it again as
/// `connect_mcp_server` does.
#[tauri::command]
pub async fn set_mcp_auth(
    app: AppHandle,
    sign_in: State<'_, SignIn>,
    id: String,
    auth: McpAuth,
) -> Result<McpServer> {
    let server = sign_in
        .set_mcp_auth(id, tidy_auth(auth), signed_in(app.clone()))
        .await?;
    sync_link(&app);
    Ok(server)
}

#[tauri::command]
pub async fn get_rayfish(thingy: Service<'_>) -> Result<Option<RayfishState>> {
    thingy.rayfish().await
}

#[tauri::command]
pub async fn create_rayfish_network(thingy: Service<'_>, name: String) -> Result<RayfishState> {
    thingy.call(CreateRayfishNetwork { name }).await
}

#[tauri::command]
pub async fn join_rayfish_network(thingy: Service<'_>, code: SecretText) -> Result<RayfishState> {
    thingy.call(JoinRayfishNetwork { code }).await
}

#[tauri::command]
pub async fn invite_to_rayfish_network(
    thingy: Service<'_>,
    network: String,
) -> Result<RayfishInvite> {
    thingy.call(InviteToRayfishNetwork { network }).await
}

#[tauri::command]
pub async fn leave_rayfish_network(thingy: Service<'_>, network: String) -> Result<RayfishState> {
    thingy.call(LeaveRayfishNetwork { network }).await
}

#[tauri::command]
pub async fn use_rayfish_for_mcp(thingy: Service<'_>, id: String) -> Result<McpServer> {
    if is_local_mcp(&id) {
        return Err(DesktopError::BadRequest(
            "Rayfish runs on the Thingy server. Local servers connect from this computer.".into(),
        ));
    }
    thingy.call(UseRayfishForMcp { id }).await
}

#[tauri::command]
pub async fn get_tailscale(thingy: Service<'_>) -> Result<Option<TailscaleState>> {
    thingy.tailscale().await
}

#[tauri::command]
pub async fn sign_in_tailscale(thingy: Service<'_>) -> Result<TailscaleState> {
    thingy.call(SignInTailscale {}).await
}

#[tauri::command]
pub async fn sign_out_tailscale(thingy: Service<'_>) -> Result<TailscaleState> {
    thingy.call(SignOutTailscale {}).await
}

#[tauri::command]
pub async fn use_tailscale_for_mcp(thingy: Service<'_>, id: String) -> Result<McpServer> {
    if is_local_mcp(&id) {
        return Err(DesktopError::BadRequest(
            "Tailscale runs on the Thingy server. Local servers connect from this computer.".into(),
        ));
    }
    thingy.call(UseTailscaleForMcp { id }).await
}

#[tauri::command]
pub async fn get_onepassword(thingy: Service<'_>) -> Result<Option<OnePasswordState>> {
    crate::error::known(thingy.call(GetOnePassword {}).await)
}

#[tauri::command]
pub async fn set_onepassword(
    thingy: Service<'_>,
    token: Option<String>,
) -> Result<OnePasswordState> {
    let token = token.map(SecretText::new);
    thingy.call(SetOnePassword { token }).await
}

#[tauri::command]
pub async fn refresh_onepassword(thingy: Service<'_>) -> Result<OnePasswordState> {
    thingy.call(RefreshOnePassword {}).await
}

#[tauri::command]
pub async fn get_kitesurf(thingy: Service<'_>) -> Result<Option<KitesurfState>> {
    thingy.kitesurf().await
}

#[tauri::command]
pub async fn set_kitesurf(thingy: Service<'_>, enabled: bool) -> Result<KitesurfState> {
    thingy.set_kitesurf(enabled).await
}

/// Moves an added server to another of the user's computers.
#[tauri::command]
pub async fn set_mcp_computer(
    thingy: Service<'_>,
    id: String,
    computer: String,
) -> Result<McpServer> {
    if is_local_mcp(&id) {
        return Err(DesktopError::BadRequest(
            "A local server stays on this computer.".into(),
        ));
    }
    thingy.call(SetMcpComputer { id, computer }).await
}

#[tauri::command]
pub async fn set_mcp_proxy(
    app: AppHandle,
    thingy: Service<'_>,
    local_mcp: State<'_, LocalMcp>,
    id: String,
    proxy: Option<SecretText>,
) -> Result<McpServer> {
    if is_local_mcp(&id) {
        let server = local_mcp.set_proxy(&id, proxy).await?;
        sync_link(&app);
        return Ok(server);
    }
    thingy.call(SetMcpProxy { id, proxy }).await
}

/// Renames server `id`; its tools and permissions stay as they are.
#[tauri::command]
pub async fn rename_mcp_server(
    app: AppHandle,
    thingy: Service<'_>,
    local_mcp: State<'_, LocalMcp>,
    id: String,
    name: String,
) -> Result<McpServer> {
    if is_local_mcp(&id) {
        let server = local_mcp.rename(&id, &name)?;
        sync_link(&app);
        return Ok(server);
    }
    thingy
        .call(RenameMcpServer {
            id,
            name: name.trim().to_owned(),
        })
        .await
}

/// `transport` with its text trimmed and rows without a name dropped.
fn tidy_transport(transport: McpTransport) -> McpTransport {
    match transport {
        McpTransport::ProxiedHttp { url, auth, proxy } => McpTransport::ProxiedHttp {
            url: url.trim().to_owned(),
            auth: tidy_auth(auth),
            proxy,
        },
        McpTransport::RayfishHttp { url, auth } => McpTransport::RayfishHttp {
            url: url.trim().to_owned(),
            auth: tidy_auth(auth),
        },
        McpTransport::TailscaleHttp { url, auth } => McpTransport::TailscaleHttp {
            url: url.trim().to_owned(),
            auth: tidy_auth(auth),
        },
        McpTransport::Http { url, auth } => McpTransport::Http {
            url: url.trim().to_owned(),
            auth: tidy_auth(auth),
        },
        McpTransport::Stdio {
            command,
            args,
            env,
            place,
            computer,
        } => McpTransport::Stdio {
            command: command.trim().to_owned(),
            args,
            env: tidy_pairs(env),
            place,
            computer,
        },
        McpTransport::StdioWithSecrets {
            command,
            args,
            env,
            secrets,
            place,
            computer,
        } => McpTransport::StdioWithSecrets {
            command: command.trim().to_owned(),
            args,
            env: tidy_pairs(env),
            secrets,
            place,
            computer,
        },
    }
}

/// `auth` with its secrets trimmed. An empty bearer token is no sign-in,
/// and headers without a name are dropped.
fn tidy_auth(auth: McpAuth) -> McpAuth {
    match auth {
        McpAuth::Bearer { token } => match token.expose().trim() {
            "" => McpAuth::None,
            token => McpAuth::Bearer {
                token: SecretText::new(token),
            },
        },
        McpAuth::Headers { headers } => McpAuth::Headers {
            headers: tidy_pairs(headers),
        },
        McpAuth::Basic { user, password } => McpAuth::Basic {
            user: user.trim().to_owned(),
            password: SecretText::new(password.expose().trim()),
        },
        auth @ (McpAuth::None | McpAuth::OAuth) => auth,
    }
}

fn tidy_pairs(pairs: Vec<McpSecretPair>) -> Vec<McpSecretPair> {
    pairs
        .into_iter()
        .filter_map(|pair| {
            let name = pair.name.trim();
            (!name.is_empty()).then(|| McpSecretPair {
                name: name.to_owned(),
                value: SecretText::new(pair.value.expose().trim()),
            })
        })
        .collect()
}

/// Connects server `id` again, signing in again when it has to.
#[tauri::command]
pub async fn connect_mcp_server(
    app: AppHandle,
    sign_in: State<'_, SignIn>,
    id: String,
) -> Result<McpServer> {
    let server = sign_in
        .connect_mcp_server(id, signed_in(app.clone()))
        .await?;
    sync_link(&app);
    Ok(server)
}

/// Once an MCP sign-in ends, Apps opens and the bar hears `mcp-signed-in`
/// with `null`, or why it failed.
fn signed_in(app: AppHandle) -> impl FnOnce(Option<String>) + Send + 'static {
    move |failed| {
        sync_link(&app);
        bar::show(&app, Some("apps"));
        app.state::<Events>().send(CoreEvent::McpSignedIn(failed));
    }
}

fn sync_link(app: &AppHandle) {
    if let Some(link) = app.try_state::<DesktopLink>() {
        link.sync();
    }
}

/// Every tool server `id` lists, and which of them Thingy uses.
#[tauri::command]
pub async fn list_mcp_tools(
    thingy: Service<'_>,
    local_mcp: State<'_, LocalMcp>,
    id: String,
) -> Result<McpTools> {
    if is_local_mcp(&id) {
        return local_mcp.list_tools(&id);
    }
    thingy.call(ListMcpTools { id }).await
}

/// Turns one tool of server `id` on or off for Thingy.
#[tauri::command]
pub async fn set_mcp_tool(
    app: AppHandle,
    thingy: Service<'_>,
    local_mcp: State<'_, LocalMcp>,
    id: String,
    tool: String,
    enabled: bool,
) -> Result<McpTools> {
    if is_local_mcp(&id) {
        let tools = local_mcp.set_tool(&id, &tool, enabled)?;
        sync_link(&app);
        return Ok(tools);
    }
    thingy.call(SetMcpTool { id, tool, enabled }).await
}

#[tauri::command]
pub async fn remove_mcp_server(
    app: AppHandle,
    thingy: Service<'_>,
    local_mcp: State<'_, LocalMcp>,
    id: String,
) -> Result<()> {
    if is_local_mcp(&id) {
        local_mcp.remove(&id).await?;
        sync_link(&app);
        return Ok(());
    }
    thingy.call(RemoveMcpServer { id }).await
}

/// Where a link the system opened Thingy with goes.
#[derive(Debug, PartialEq, Eq)]
enum Route {
    /// A share link, as the window reads it.
    Share(SecretText),
    Assistant,
    SignIn,
}

/// The share link with `ticket`, or with none, which the window says is no share link.
fn share(ticket: Option<&str>) -> Route {
    Route::Share(SecretText::new(format!(
        "{}{}",
        crate::chat::shares::LINK,
        ticket.unwrap_or_default()
    )))
}

/// Reads where `link` goes: the one place that does. The scheme and the host
/// must be exact, with no user, password or port, so that no address passes
/// Android's filter as one thing and is taken here as another. A phone takes
/// share links only, as any web page or app can send it an address.
fn route(link: &str, phone: bool) -> Option<Route> {
    let url = Url::parse(link).ok()?;
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return None;
    }

    match (url.scheme(), url.host_str()?) {
        // A share address always shows something. Trackers add a query and
        // some apps a slash, so only the fragment is read.
        ("thingy", "share") => {
            let ticket = matches!(url.path(), "" | "/")
                .then(|| url.fragment())
                .flatten();
            Some(share(ticket))
        }
        ("thingy", "assistant") if !phone => Some(Route::Assistant),
        ("thingy", "oauth") if !phone => Some(Route::SignIn),
        _ => None,
    }
}

/// Takes a `thingy://` link macOS opened Thingy with. The end of an MCP sign-in the assistant
/// started in a chat goes to the server, and the user back to that chat; Apps opens only to
/// say why one failed.
pub fn open_link(app: &AppHandle, url: &str) {
    match route(url, cfg!(any(target_os = "android", target_os = "ios"))) {
        None => return,
        Some(Route::Share(link)) => return crate::chat::shares::open_link(app, link),
        Some(Route::Assistant) => return crate::thingy::assistant::open_link(app, url),
        Some(Route::SignIn) => {}
    }

    let callback = match mcp_link(url) {
        None => return,
        Some(McpLink::Cancelled) => return back_to_chat(app),
        Some(McpLink::Finish(callback)) => callback,
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let local_mcp = app.state::<LocalMcp>().inner().clone();
        let finished = if local_mcp.has_pending_sign_in(&callback.state) {
            let result = local_mcp.finish_sign_in(callback).await;
            sync_link(&app);
            result
        } else {
            let thingy = app.state::<Arc<Thingy>>().inner().clone();
            thingy.finish_mcp_sign_in(callback).await
        };

        match finished {
            Ok(()) => {
                back_to_chat(&app);
                app.state::<Events>().send(CoreEvent::McpSignedIn(None));
            }
            Err(error) => signed_in(app)(Some(error.to_string())),
        }
    });
}

/// Shows the chat again after the browser: in the main window when it is open, else in the bar.
fn back_to_chat(app: &AppHandle) {
    let window_open = app
        .get_webview_window(center::window::LABEL)
        .is_some_and(|window| window.is_visible().unwrap_or(false));

    if !window_open {
        return bar::show(app, Some("open"));
    }

    if let Err(error) = center::open(app) {
        log::warn!("opening the window after a sign-in: {error}");
    }
}

#[cfg(test)]
#[path = "../tests/settings_apps.rs"]
mod tests;
