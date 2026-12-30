//! Live MCP client connections, OAuth sign-in flows and tool calls for local
//! desktop MCP servers.

use std::{
    borrow::Cow,
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::Context;
use async_trait::async_trait;
use rmcp::{
    ErrorData, ServiceExt,
    model::{
        CallToolRequestParams, ClientCapabilities, ClientConfig, ContentBlock, Implementation,
        ProtocolVersion, ResourceContents, ServerNotification, ServerRequest,
    },
    service::{
        ClientInitializeError, NotificationContext, RequestContext, RoleClient, RunningService,
        Service, ServiceRole,
    },
    transport::{
        StreamableHttpClientTransport,
        auth::{
            AuthClient, AuthError, AuthorizationManager, AuthorizationRequest, CredentialStore,
            OAuthClientConfig, OAuthState, OAuthTokenResponse, StoredCredentials,
        },
        streamable_http_client::{StreamableHttpClientTransportConfig, StreamableHttpError},
    },
};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use thingy_proto::{
    McpAuth, McpCallback, McpConnect, McpProcess, McpServer, McpTools, McpTransport,
    PermissionLevel,
    desktop::{LocalMcpContent, LocalMcpServer, StdioEnv},
    owner::Owner,
};
use tokio::{process::Child, sync::watch, time::timeout};
use url::Url;

use super::store::{
    CachedTool, LOCAL_LABEL_MAX, LocalEntry, LocalTransport, SavedAuth, check_url,
    choose_tools_off, env_map, load_entries, local_server_id, parse_transport, save_entries,
};
use crate::{
    desktop::mcp::{spawn_local, stderr_tail, stop_local},
    error::{DesktopError, Result},
    settings::apps::{PermissionsView, ToolsView},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(60);
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
const FLOW_TTL: Duration = Duration::from_secs(10 * 60);
const IDLE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const MCP_APP_CALLBACK: &str = "thingy://oauth/mcp";
const EXTRA_PROTOCOL_VERSIONS: &[&str] = &["2026-01-26"];

type McpService = RunningService<RoleClient, DesktopMcpClient>;

pub(super) struct Manager {
    path: Option<PathBuf>,
    entries: Mutex<Vec<LocalEntry>>,
    slots: Mutex<HashMap<String, Arc<SlotHandle>>>,
    flows: Mutex<HashMap<String, PendingFlow>>,
    pushed: watch::Sender<Vec<LocalMcpServer>>,
}

#[derive(Default)]
struct SlotHandle {
    owner: Owner<Option<LiveConnection>>,
    state: Mutex<SlotState>,
}

#[derive(Default)]
struct SlotState {
    service: Option<Arc<McpService>>,
    last_failure: Option<String>,
}

impl SlotHandle {
    fn set_live(&self, service: Arc<McpService>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.service = Some(service);
        state.last_failure = None;
    }

    fn set_failed(&self, reason: String) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.service = None;
        state.last_failure = Some(reason);
    }

    fn clear_service(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.service = None;
    }

    fn process(&self) -> McpProcess {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(service) = &state.service
            && !service.is_closed()
        {
            return McpProcess::Running;
        }
        if let Some(reason) = &state.last_failure {
            return McpProcess::Failed {
                reason: reason.clone(),
            };
        }
        McpProcess::Stopped
    }
}

struct LiveConnection {
    service: Arc<McpService>,
    child: Option<Child>,
    stderr: Option<Arc<Mutex<String>>>,
    last_used: Instant,
}

struct PendingFlow {
    server_id: String,
    started: Instant,
    oauth: OAuthState,
}

impl Manager {
    pub(super) fn load(path: Option<PathBuf>) -> Arc<Self> {
        let entries = path.as_deref().map(load_entries).unwrap_or_default();
        let initial = entries.iter().filter_map(LocalEntry::to_pushed).collect();
        let (pushed, _) = watch::channel(initial);

        Arc::new(Self {
            path,
            entries: Mutex::new(entries),
            slots: Mutex::new(HashMap::new()),
            flows: Mutex::new(HashMap::new()),
            pushed,
        })
    }

    pub(super) fn list(&self) -> Vec<McpServer> {
        let entries = self.lock_entries().clone();
        entries
            .iter()
            .map(|entry| entry.to_server_info(self.process_state(&entry.id)))
            .collect()
    }

    pub(super) fn pushed(&self) -> Vec<LocalMcpServer> {
        self.pushed.borrow().clone()
    }

    pub(super) fn subscribe_pushed(&self) -> watch::Receiver<Vec<LocalMcpServer>> {
        self.pushed.subscribe()
    }

    pub(super) async fn add(
        self: &Arc<Self>,
        name: String,
        transport: McpTransport,
        redirect_uri: Option<String>,
    ) -> Result<McpConnect> {
        let label = check_label(&name)?;
        let transport = parse_transport(transport)?;
        let id = {
            let entries = self.lock_entries();
            if entries
                .iter()
                .any(|item| item.name.eq_ignore_ascii_case(&label))
            {
                return Err(DesktopError::BadRequest(format!(
                    "You already have a local server called {label}."
                )));
            }
            local_server_id(&label, &entries)?
        };

        let entry = LocalEntry {
            id: id.clone(),
            name: label,
            transport,
            icon_url: None,
            cached_tools: Vec::new(),
            instructions: None,
            tools_off: Vec::new(),
            level: PermissionLevel::Ask {},
            allowed: Vec::new(),
            connected: false,
        };
        self.lock_entries().push(entry);

        match self.connect_entry(&id, redirect_uri.as_deref(), true).await {
            Ok(connect) => Ok(connect),
            Err(error) => {
                self.close_slot(&id).await;
                self.lock_entries().retain(|item| item.id != id);
                self.persist_and_publish();
                Err(error)
            }
        }
    }

    pub(super) async fn reconnect(
        self: &Arc<Self>,
        id: &str,
        redirect_uri: Option<String>,
    ) -> Result<McpConnect> {
        self.ensure_exists(id)?;
        self.close_slot(id).await;
        self.connect_entry(id, redirect_uri.as_deref(), false).await
    }

    pub(super) async fn set_auth(
        self: &Arc<Self>,
        id: &str,
        auth: McpAuth,
        redirect_uri: Option<String>,
    ) -> Result<McpConnect> {
        let parsed = SavedAuth::from_proto(auth)?;
        let previous = {
            let mut entries = self.lock_entries();
            let entry = entries
                .iter_mut()
                .find(|item| item.id == id)
                .ok_or_else(|| DesktopError::BadRequest("Local MCP server not found.".into()))?;
            let old = entry.clone();
            match &mut entry.transport {
                LocalTransport::Http {
                    auth: slot,
                    proxy,
                    sign_in,
                    credentials,
                    ..
                } => {
                    if matches!(parsed, SavedAuth::OAuth) && proxy.is_some() {
                        return Err(DesktopError::BadRequest(
                            "OAuth sign-in through an MCP proxy is unsupported.".into(),
                        ));
                    }
                    let keeps_oauth = matches!(parsed, SavedAuth::None | SavedAuth::OAuth);
                    *slot = parsed;
                    *sign_in = false;
                    if !keeps_oauth {
                        *credentials = None;
                    }
                }
                LocalTransport::Stdio { .. } => {
                    return Err(DesktopError::BadRequest(
                        "Only a server reached by URL signs in.".into(),
                    ));
                }
            }
            old
        };

        self.close_slot(id).await;
        match self.connect_entry(id, redirect_uri.as_deref(), false).await {
            Ok(connect) => Ok(connect),
            Err(error) => {
                self.restore_entry(previous);
                self.close_slot(id).await;
                self.persist_and_publish();
                Err(error)
            }
        }
    }

    pub(super) async fn set_proxy(
        self: &Arc<Self>,
        id: &str,
        proxy: Option<SecretString>,
    ) -> Result<McpServer> {
        let previous = {
            let mut entries = self.lock_entries();
            let entry = entries
                .iter_mut()
                .find(|item| item.id == id)
                .ok_or_else(|| DesktopError::BadRequest("Local MCP server not found.".into()))?;
            let old = entry.clone();
            match &mut entry.transport {
                LocalTransport::Http {
                    auth,
                    proxy: slot,
                    sign_in,
                    ..
                } => {
                    if proxy.is_some() && (*sign_in || matches!(auth, SavedAuth::OAuth)) {
                        return Err(DesktopError::BadRequest(
                            "OAuth sign-in through an MCP proxy is unsupported.".into(),
                        ));
                    }
                    *slot = proxy;
                }
                LocalTransport::Stdio { .. } => {
                    return Err(DesktopError::BadRequest(
                        "Only HTTP servers support proxies.".into(),
                    ));
                }
            }
            old
        };

        self.close_slot(id).await;
        match self.connect_entry(id, None, false).await {
            Ok(connect) if connect.auth_url.is_none() && connect.server.connected => {
                Ok(connect.server)
            }
            Ok(_) => {
                self.restore_entry(previous);
                self.close_slot(id).await;
                self.persist_and_publish();
                Err(DesktopError::BadRequest(
                    "Change sign-in before changing this proxy.".into(),
                ))
            }
            Err(error) => {
                self.restore_entry(previous);
                self.close_slot(id).await;
                self.persist_and_publish();
                Err(error)
            }
        }
    }

    pub(super) fn rename(&self, id: &str, name: &str) -> Result<McpServer> {
        let label = check_label(name)?;
        let server = {
            let mut entries = self.lock_entries();
            if entries
                .iter()
                .any(|other| other.id != id && other.name.eq_ignore_ascii_case(&label))
            {
                return Err(DesktopError::BadRequest(format!(
                    "You already have a local server called {label}."
                )));
            }
            let entry = entries
                .iter_mut()
                .find(|item| item.id == id)
                .ok_or_else(|| DesktopError::BadRequest("Local MCP server not found.".into()))?;
            entry.name = label;
            entry.clone()
        };

        self.persist_and_publish();
        Ok(server.to_server_info(self.process_state(id)))
    }

    pub(super) async fn remove(&self, id: &str) -> Result<()> {
        let existed = {
            let mut entries = self.lock_entries();
            let before = entries.len();
            entries.retain(|item| item.id != id);
            entries.len() != before
        };
        if !existed {
            return Err(DesktopError::BadRequest(
                "Local MCP server not found.".into(),
            ));
        }

        self.close_slot(id).await;
        self.slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
        self.persist_and_publish();
        Ok(())
    }

    pub(super) fn list_tools(&self, id: &str) -> Result<McpTools> {
        let entry = self.entry_of(id)?;
        Ok(entry.tool_list())
    }

    pub(super) fn set_tool(&self, id: &str, tool: &str, enabled: bool) -> Result<McpTools> {
        let tools = {
            let mut entries = self.lock_entries();
            let entry = entries
                .iter_mut()
                .find(|item| item.id == id)
                .ok_or_else(|| DesktopError::BadRequest("Local MCP server not found.".into()))?;
            entry.tools_off = choose_tools_off(&entry.tools_off, tool, enabled);
            entry.tool_list()
        };

        self.persist_and_publish();
        Ok(tools)
    }

    pub(super) fn app_tools(&self, id: &str) -> Result<ToolsView> {
        Ok(self.entry_of(id)?.app_tools_view())
    }

    pub(super) fn app_permissions(&self, id: &str) -> Result<PermissionsView> {
        Ok(self.entry_of(id)?.app_permissions_view())
    }

    pub(super) fn set_permissions(
        &self,
        id: &str,
        level: PermissionLevel,
        allowed: Vec<String>,
    ) -> Result<()> {
        {
            let mut entries = self.lock_entries();
            let entry = entries
                .iter_mut()
                .find(|item| item.id == id)
                .ok_or_else(|| DesktopError::BadRequest("Local MCP server not found.".into()))?;
            let known = entry.known_action_slugs();
            let mut filtered: Vec<String> = allowed
                .into_iter()
                .map(|slug| slug.to_ascii_uppercase())
                .filter(|slug| known.contains(slug))
                .collect();
            filtered.sort();
            filtered.dedup();
            entry.level = level;
            entry.allowed = filtered;
        }

        self.persist_and_publish();
        Ok(())
    }

    pub(super) fn allow_tool(&self, id: &str, tool: &str) -> std::result::Result<(), String> {
        let slug = tool.trim().to_ascii_uppercase();
        {
            let mut entries = self.lock_entries();
            let entry = entries
                .iter_mut()
                .find(|item| item.id == id)
                .ok_or_else(|| {
                    format!("Local MCP server {id} is not available on this computer.")
                })?;
            if entry.known_action_slugs().contains(&slug) && !entry.allowed.contains(&slug) {
                entry.allowed.push(slug);
                entry.allowed.sort();
            }
        }

        self.persist_and_publish();
        Ok(())
    }

    pub(super) fn has_pending_sign_in(&self, state: &str) -> bool {
        self.flows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(state)
            .is_some_and(|flow| flow.started.elapsed() < FLOW_TTL)
    }

    pub(super) async fn finish_sign_in(self: &Arc<Self>, callback: McpCallback) -> Result<()> {
        let mut pending = {
            let mut flows = self.flows.lock().unwrap_or_else(PoisonError::into_inner);
            flows.retain(|_, flow| flow.started.elapsed() < FLOW_TTL);
            flows.remove(&callback.state)
        }
        .ok_or_else(|| {
            DesktopError::BadRequest("That sign-in expired. Connect the server again.".into())
        })?;

        pending
            .oauth
            .handle_callback_with_issuer(
                &callback.code,
                &callback.state,
                callback.issuer.as_deref(),
            )
            .await
            .map_err(|error| {
                DesktopError::BadRequest(format!("Sign-in did not complete: {error}"))
            })?;

        let _ = self.connect_entry(&pending.server_id, None, false).await?;
        Ok(())
    }

    pub(super) async fn call(
        self: &Arc<Self>,
        id: &str,
        tool: &str,
        arguments_json: &str,
    ) -> std::result::Result<(Vec<LocalMcpContent>, bool), String> {
        let entry = self
            .entry_of(id)
            .map_err(|_| format!("Local MCP server {id} is not configured on this computer."))?;
        let args: Value = serde_json::from_str(arguments_json)
            .map_err(|error| format!("Invalid tool arguments: {error}"))?;
        let arguments = match args {
            Value::Object(map) => Some(map),
            Value::Null => None,
            _ => return Err("Tool arguments must be a JSON object.".to_owned()),
        };

        let slot = self.slot_of(id);
        let manager = Arc::clone(self);
        let id_owned = id.to_owned();
        let entry_for_open = entry.clone();
        let slot_for_open = Arc::clone(&slot);
        let service = slot
            .owner
            .run(move |live_slot| {
                Box::pin(async move {
                    let idle = live_slot
                        .as_ref()
                        .is_some_and(|live| live.last_used.elapsed() >= IDLE_TIMEOUT);
                    if idle {
                        slot_for_open.clear_service();
                        drop_live(live_slot).await;
                    }

                    if let Some(live) = live_slot.as_mut()
                        && !live.service.is_closed()
                    {
                        live.last_used = Instant::now();
                        return Ok(live.service.clone());
                    }

                    slot_for_open.clear_service();
                    drop_live(live_slot).await;
                    match manager.open_service(&entry_for_open).await {
                        Ok((live, tools, instructions)) => {
                            let service = live.service.clone();
                            slot_for_open.set_live(service.clone());
                            *live_slot = Some(live);
                            manager.update_cached(&id_owned, tools, instructions);
                            Ok(service)
                        }
                        Err(OpenError::NeedsAuth) => {
                            manager.mark_disconnected(&id_owned);
                            Err(format!(
                                "{} needs to sign in again on this computer.",
                                entry_for_open.name
                            ))
                        }
                        Err(OpenError::Failed(reason)) => {
                            slot_for_open.set_failed(reason.clone());
                            Err(format!(
                                "{} could not connect: {reason}",
                                entry_for_open.name
                            ))
                        }
                    }
                })
            })
            .await?;

        let mut params = CallToolRequestParams::new(tool.to_owned());
        if let Some(arguments) = arguments {
            params = params.with_arguments(arguments);
        }

        let called = timeout(CALL_TIMEOUT, service.call_tool(params)).await;
        match called {
            Ok(Ok(result)) => {
                let is_error = result.is_error.unwrap_or(false);
                let content = result.content.into_iter().map(content_from_rmcp).collect();
                Ok((content, is_error))
            }
            Ok(Err(error)) => {
                if service.is_closed() {
                    let slot_state = Arc::clone(&slot);
                    let failed_service = service.clone();
                    slot.owner
                        .run(move |live_slot| {
                            Box::pin(async move {
                                if let Some(live) = live_slot.as_ref()
                                    && Arc::ptr_eq(&live.service, &failed_service)
                                {
                                    slot_state.set_failed(stopped_reason(live));
                                    drop_live(live_slot).await;
                                }
                            })
                        })
                        .await;
                }
                Err(format!("{error}"))
            }
            Err(_) => {
                let slot_state = Arc::clone(&slot);
                let timed_out_service = service.clone();
                slot.owner
                    .run(move |live_slot| {
                        Box::pin(async move {
                            if let Some(live) = live_slot.as_ref()
                                && Arc::ptr_eq(&live.service, &timed_out_service)
                            {
                                slot_state.clear_service();
                                drop_live(live_slot).await;
                            }
                        })
                    })
                    .await;
                Err(format!(
                    "{} did not answer within {} seconds.",
                    entry.name,
                    CALL_TIMEOUT.as_secs()
                ))
            }
        }
    }

    pub(super) async fn stop_all(&self) {
        let slots: Vec<Arc<SlotHandle>> = self
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();

        for slot in slots {
            let slot_state = Arc::clone(&slot);
            slot.owner
                .run(move |live_slot| {
                    Box::pin(async move {
                        slot_state.clear_service();
                        drop_live(live_slot).await;
                    })
                })
                .await;
        }
    }

    // ---------- Connection helpers ----------

    async fn connect_entry(
        self: &Arc<Self>,
        id: &str,
        redirect_uri: Option<&str>,
        adding: bool,
    ) -> Result<McpConnect> {
        let entry = self.entry_of(id)?;
        let wants_oauth = matches!(
            &entry.transport,
            LocalTransport::Http {
                auth: SavedAuth::OAuth,
                credentials: None,
                ..
            } | LocalTransport::Http {
                sign_in: true,
                credentials: None,
                ..
            }
        );

        if !wants_oauth {
            let slot = self.slot_of(id);
            let slot_state = Arc::clone(&slot);
            let manager = Arc::clone(self);
            let entry_for_open = entry.clone();
            let opened = slot
                .owner
                .run(move |live_slot| {
                    Box::pin(async move {
                        slot_state.clear_service();
                        drop_live(live_slot).await;
                        match manager.open_service(&entry_for_open).await {
                            Ok((live, tools, instructions)) => {
                                slot_state.set_live(live.service.clone());
                                *live_slot = Some(live);
                                Ok((tools, instructions))
                            }
                            Err(error) => Err(error),
                        }
                    })
                })
                .await;

            match opened {
                Ok((tools, instructions)) => {
                    let server = self.mark_connected(id, tools, instructions)?;
                    return Ok(McpConnect {
                        server,
                        auth_url: None,
                    });
                }
                Err(OpenError::NeedsAuth)
                    if matches!(
                        &entry.transport,
                        LocalTransport::Http {
                            auth: SavedAuth::None | SavedAuth::OAuth,
                            proxy: None,
                            ..
                        }
                    ) => {}
                Err(OpenError::NeedsAuth) => {
                    return Err(DesktopError::BadRequest(format!(
                        "{} refused the sign-in. Check the credentials.",
                        entry.name
                    )));
                }
                Err(OpenError::Failed(reason)) => {
                    if matches!(entry.transport, LocalTransport::Stdio { .. }) {
                        slot.set_failed(reason.clone());
                    }
                    let message = match &entry.transport {
                        LocalTransport::Http { proxy: Some(_), .. } => format!(
                            "Could not connect to {} through its proxy. Check the proxy, URL and credentials.",
                            entry.name
                        ),
                        LocalTransport::Http { .. } => {
                            format!("Thingy could not connect to {}. Check the URL.", entry.name)
                        }
                        LocalTransport::Stdio { .. } => {
                            format!("{} did not start: {reason}", entry.name)
                        }
                    };
                    if !adding {
                        self.persist_and_publish();
                    }
                    return Err(DesktopError::BadRequest(message));
                }
            }
        }

        let LocalTransport::Http { url, .. } = &entry.transport else {
            return Err(DesktopError::BadRequest(format!(
                "Thingy could not connect to {}.",
                entry.name
            )));
        };

        let auth_url = self.start_oauth(id, &entry.name, url, redirect_uri).await?;
        let server = self.mark_needs_sign_in(id)?;
        Ok(McpConnect { server, auth_url })
    }

    async fn open_service(
        self: &Arc<Self>,
        entry: &LocalEntry,
    ) -> std::result::Result<(LiveConnection, Vec<CachedTool>, Option<String>), OpenError> {
        install_tls();

        match &entry.transport {
            LocalTransport::Http {
                url,
                auth,
                proxy,
                sign_in,
                credentials,
            } => {
                if (*sign_in || matches!(auth, SavedAuth::OAuth)) && proxy.is_none() {
                    if let Some(creds) = credentials {
                        return self.open_oauth_http(&entry.id, url, creds).await;
                    }
                    return Err(OpenError::NeedsAuth);
                }

                if matches!(auth, SavedAuth::None)
                    && proxy.is_none()
                    && let Some(creds) = credentials
                {
                    match self.open_oauth_http(&entry.id, url, creds).await {
                        Ok(opened) => return Ok(opened),
                        Err(OpenError::NeedsAuth) => {}
                        Err(other) => return Err(other),
                    }
                }

                let headers = auth
                    .headers()
                    .map_err(|error| OpenError::Failed(error.to_string()))?;
                let mut builder = reqwest::Client::builder().default_headers(headers);
                if let Some(proxy) = proxy {
                    let parsed = reqwest::Proxy::all(proxy.expose_secret())
                        .map_err(|error| OpenError::Failed(error.to_string()))?;
                    builder = builder.proxy(parsed);
                }
                let client = builder
                    .build()
                    .map_err(|error| OpenError::Failed(error.to_string()))?;
                let config = StreamableHttpClientTransportConfig::with_uri(url.as_str());
                let transport = StreamableHttpClientTransport::with_client(client, config);
                let service = connect_service(transport).await?;
                read_offered(service, None, None).await
            }
            LocalTransport::Stdio { command, args, env } => {
                let (mut child, stderr) = spawn_local(command, args, StdioEnv(env_map(env)))
                    .await
                    .map_err(OpenError::Failed)?;
                let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
                    stop_local(&mut child).await;
                    return Err(OpenError::Failed(
                        "Process input and output were not open.".into(),
                    ));
                };

                match connect_service((stdout, stdin)).await {
                    Ok(service) => read_offered(service, Some(child), Some(stderr)).await,
                    Err(OpenError::Failed(reason)) => {
                        stop_local(&mut child).await;
                        let said = stderr_tail(&stderr);
                        let detail = if said.is_empty() {
                            reason
                        } else {
                            format!("{reason} ({said})")
                        };
                        Err(OpenError::Failed(detail))
                    }
                    Err(OpenError::NeedsAuth) => {
                        stop_local(&mut child).await;
                        Err(OpenError::NeedsAuth)
                    }
                }
            }
        }
    }

    async fn open_oauth_http(
        self: &Arc<Self>,
        id: &str,
        url: &str,
        stored_value: &Value,
    ) -> std::result::Result<(LiveConnection, Vec<CachedTool>, Option<String>), OpenError> {
        let creds: StoredCredentials =
            serde_json::from_value(stored_value.clone()).map_err(|_| OpenError::NeedsAuth)?;
        let Some(mut token_response) = creds.token_response else {
            return Err(OpenError::NeedsAuth);
        };

        let store = LocalCredentialStore {
            manager: self.clone(),
            server_id: id.to_owned(),
        };
        let received_at = creds.token_received_at.unwrap_or(0);
        let expires_in = serde_json::to_value(&token_response)
            .ok()
            .and_then(|v| v.get("expires_in")?.as_u64());
        let expired =
            expires_in.is_some_and(|ttl| now_epoch_secs().saturating_sub(received_at) >= ttl);

        if expired {
            let has_refresh = serde_json::to_value(&token_response)
                .ok()
                .and_then(|v| v.get("refresh_token")?.as_str().map(|_| ()))
                .is_some();
            if !has_refresh {
                let _ = store.clear().await;
                return Err(OpenError::NeedsAuth);
            }

            let mut mgr = build_auth_manager(url, &creds.client_id, token_response)
                .await
                .map_err(|_| OpenError::NeedsAuth)?;
            mgr.set_credential_store(store.clone());
            token_response = mgr
                .refresh_token()
                .await
                .map_err(|_| OpenError::NeedsAuth)?;
        }

        let seed = access_token_of(&token_response);
        let mut mgr = build_auth_manager(url, &creds.client_id, token_response)
            .await
            .map_err(|_| OpenError::NeedsAuth)?;
        mgr.set_credential_store(RefreshStore { inner: store, seed });

        let auth_client = AuthClient::new(reqwest::Client::default(), mgr);
        let config = StreamableHttpClientTransportConfig::with_uri(url);
        let transport = StreamableHttpClientTransport::with_client(auth_client, config);
        let service = connect_service(transport).await?;
        read_offered(service, None, None).await
    }

    async fn start_oauth(
        self: &Arc<Self>,
        id: &str,
        label: &str,
        url: &str,
        redirect_uri: Option<&str>,
    ) -> Result<Option<String>> {
        let Some(redirect_uri) = redirect_uri else {
            self.flows
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|_, flow| flow.server_id != id);
            return Ok(None);
        };

        install_tls();
        let store = LocalCredentialStore {
            manager: self.clone(),
            server_id: id.to_owned(),
        };

        let mut chosen = None;
        for candidate in redirect_choices(redirect_uri) {
            let Ok(mut oauth_state) = OAuthState::new(url, None).await else {
                continue;
            };
            if let OAuthState::Unauthorized(ref mut mgr) = oauth_state {
                mgr.set_credential_store(store.clone());
            }
            let request = AuthorizationRequest::new(&candidate).with_client_name("Thingy");
            if oauth_state.start_authorization(request).await.is_ok()
                && let Ok(auth_url) = oauth_state.get_authorization_url().await
            {
                chosen = Some((oauth_state, auth_url));
                break;
            }
        }

        let Some((oauth_state, auth_url)) = chosen else {
            return Err(DesktopError::BadRequest(format!(
                "{label} offers no browser sign-in. Pick another sign-in method."
            )));
        };

        let state = Url::parse(&auth_url)
            .ok()
            .and_then(|parsed| {
                parsed
                    .query_pairs()
                    .find(|(k, _)| k == "state")
                    .map(|(_, v)| v.into_owned())
            })
            .ok_or_else(|| {
                DesktopError::BadRequest(format!(
                    "{label}'s sign-in link was missing an OAuth state parameter."
                ))
            })?;

        let mut flows = self.flows.lock().unwrap_or_else(PoisonError::into_inner);
        flows.retain(|_, flow| flow.started.elapsed() < FLOW_TTL && flow.server_id != id);
        flows.insert(
            state,
            PendingFlow {
                server_id: id.to_owned(),
                started: Instant::now(),
                oauth: oauth_state,
            },
        );

        Ok(Some(auth_url))
    }

    async fn close_slot(&self, id: &str) {
        let slot = self
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned();
        if let Some(slot) = slot {
            let slot_state = Arc::clone(&slot);
            slot.owner
                .run(move |live_slot| {
                    Box::pin(async move {
                        slot_state.clear_service();
                        drop_live(live_slot).await;
                    })
                })
                .await;
        }
    }

    fn slot_of(&self, id: &str) -> Arc<SlotHandle> {
        self.slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(id.to_owned())
            .or_default()
            .clone()
    }

    fn process_state(&self, id: &str) -> Option<McpProcess> {
        let slot = self
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()?;
        Some(slot.process())
    }

    fn mark_connected(
        &self,
        id: &str,
        tools: Vec<CachedTool>,
        instructions: Option<String>,
    ) -> Result<McpServer> {
        let entry = {
            let mut entries = self.lock_entries();
            let entry = entries
                .iter_mut()
                .find(|item| item.id == id)
                .ok_or_else(|| DesktopError::BadRequest("Local MCP server not found.".into()))?;
            entry.cached_tools = tools;
            entry.instructions = instructions;
            entry.connected = true;
            entry.clone()
        };

        self.persist_and_publish();
        Ok(entry.to_server_info(self.process_state(id)))
    }

    fn mark_needs_sign_in(&self, id: &str) -> Result<McpServer> {
        let entry = {
            let mut entries = self.lock_entries();
            let entry = entries
                .iter_mut()
                .find(|item| item.id == id)
                .ok_or_else(|| DesktopError::BadRequest("Local MCP server not found.".into()))?;
            entry.connected = false;
            if let LocalTransport::Http {
                sign_in,
                credentials,
                ..
            } = &mut entry.transport
            {
                *sign_in = true;
                *credentials = None;
            }
            entry.clone()
        };

        self.persist_and_publish();
        Ok(entry.to_server_info(None))
    }

    fn mark_disconnected(&self, id: &str) {
        {
            let mut entries = self.lock_entries();
            if let Some(entry) = entries.iter_mut().find(|item| item.id == id) {
                entry.connected = false;
            }
        }
        self.persist_and_publish();
    }

    fn update_cached(&self, id: &str, tools: Vec<CachedTool>, instructions: Option<String>) {
        let mut changed = false;
        {
            let mut entries = self.lock_entries();
            if let Some(entry) = entries.iter_mut().find(|item| item.id == id)
                && (entry.cached_tools != tools
                    || entry.instructions != instructions
                    || !entry.connected)
            {
                entry.cached_tools = tools;
                entry.instructions = instructions;
                entry.connected = true;
                changed = true;
            }
        }
        if changed {
            self.persist_and_publish();
        }
    }

    fn save_credentials(&self, id: &str, value: Option<Value>) {
        {
            let mut entries = self.lock_entries();
            if let Some(entry) = entries.iter_mut().find(|item| item.id == id)
                && let LocalTransport::Http {
                    sign_in,
                    credentials,
                    ..
                } = &mut entry.transport
            {
                if value.is_some() {
                    *sign_in = true;
                }
                *credentials = value;
            }
        }
        self.persist_only();
    }

    fn load_credentials(&self, id: &str) -> Option<Value> {
        let entries = self.lock_entries();
        let entry = entries.iter().find(|item| item.id == id)?;
        match &entry.transport {
            LocalTransport::Http { credentials, .. } => credentials.clone(),
            LocalTransport::Stdio { .. } => None,
        }
    }

    fn restore_entry(&self, previous: LocalEntry) {
        let mut entries = self.lock_entries();
        if let Some(slot) = entries.iter_mut().find(|item| item.id == previous.id) {
            *slot = previous;
        }
    }

    fn ensure_exists(&self, id: &str) -> Result<()> {
        let _ = self.entry_of(id)?;
        Ok(())
    }

    fn entry_of(&self, id: &str) -> Result<LocalEntry> {
        self.lock_entries()
            .iter()
            .find(|item| item.id == id)
            .cloned()
            .ok_or_else(|| DesktopError::BadRequest("Local MCP server not found.".into()))
    }

    fn persist_only(&self) {
        if let Some(path) = &self.path {
            let snapshot = self.lock_entries().clone();
            save_entries(path, &snapshot);
        }
    }

    fn persist_and_publish(&self) {
        let snapshot = self.lock_entries().clone();
        if let Some(path) = &self.path {
            save_entries(path, &snapshot);
        }
        let next: Vec<LocalMcpServer> = snapshot.iter().filter_map(LocalEntry::to_pushed).collect();
        self.pushed.send_if_modified(|current| {
            if *current == next {
                return false;
            }
            *current = next;
            true
        });
    }

    fn lock_entries(&self) -> std::sync::MutexGuard<'_, Vec<LocalEntry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

enum OpenError {
    NeedsAuth,
    Failed(String),
}

fn check_label(raw: &str) -> Result<String> {
    let label = raw.trim();
    let count = label.chars().count();
    if label.is_empty() || count > LOCAL_LABEL_MAX {
        return Err(DesktopError::BadRequest(format!(
            "Give the server a name of 1 to {LOCAL_LABEL_MAX} characters."
        )));
    }
    if !label.chars().any(char::is_alphanumeric) {
        return Err(DesktopError::BadRequest(
            "The name needs at least one letter or digit.".into(),
        ));
    }
    Ok(label.to_owned())
}

fn install_tls() {
    let _ = thingy_proto::https::crypto_provider().install_default();
}

async fn connect_service<T, E, A>(transport: T) -> std::result::Result<McpService, OpenError>
where
    T: rmcp::transport::IntoTransport<RoleClient, E, A>,
    E: std::error::Error + Send + Sync + 'static,
{
    let connecting = client_info().serve(transport);
    match timeout(CONNECT_TIMEOUT, connecting).await {
        Ok(Ok(service)) => Ok(service),
        Ok(Err(error)) => {
            let anyhow_err = anyhow::Error::from(error);
            if is_auth_refused(&anyhow_err) {
                Err(OpenError::NeedsAuth)
            } else {
                Err(OpenError::Failed(format!("{anyhow_err:#}")))
            }
        }
        Err(_) => Err(OpenError::Failed("Connection timed out.".into())),
    }
}

async fn read_offered(
    service: McpService,
    mut child: Option<Child>,
    stderr: Option<Arc<Mutex<String>>>,
) -> std::result::Result<(LiveConnection, Vec<CachedTool>, Option<String>), OpenError> {
    let instructions = service
        .peer_info()
        .and_then(|info| info.instructions.clone());

    match timeout(CONNECT_TIMEOUT, service.list_all_tools()).await {
        Ok(Ok(tools)) => {
            let cached = tools.iter().map(CachedTool::from_rmcp).collect();
            let live = LiveConnection {
                service: Arc::new(service),
                child,
                stderr,
                last_used: Instant::now(),
            };
            Ok((live, cached, instructions))
        }
        Ok(Err(error)) => {
            let _ = service.cancel().await;
            if let Some(child) = &mut child {
                stop_local(child).await;
            }
            let anyhow_err = anyhow::Error::from(error);
            if is_auth_refused(&anyhow_err) {
                Err(OpenError::NeedsAuth)
            } else {
                Err(OpenError::Failed(format!("{anyhow_err:#}")))
            }
        }
        Err(_) => {
            let _ = service.cancel().await;
            if let Some(child) = &mut child {
                stop_local(child).await;
            }
            Err(OpenError::Failed("Listing tools timed out.".into()))
        }
    }
}

async fn drop_live(slot: &mut Option<LiveConnection>) {
    let Some(mut live) = slot.take() else {
        return;
    };

    if let Ok(service) = Arc::try_unwrap(live.service) {
        let _ = service.cancel().await;
    }

    if let Some(child) = &mut live.child {
        stop_local(child).await;
    }
}

fn stopped_reason(live: &LiveConnection) -> String {
    let said = live.stderr.as_deref().map(stderr_tail).unwrap_or_default();
    if said.is_empty() {
        "It stopped.".to_owned()
    } else {
        format!("It stopped. It said: {said}")
    }
}

fn is_auth_refused(error: &anyhow::Error) -> bool {
    if let Some(auth) = error.downcast_ref::<AuthError>() {
        return matches!(
            auth,
            AuthError::AuthorizationRequired | AuthError::TokenRefreshRejected(_)
        );
    }

    let Some(ClientInitializeError::TransportError { error, .. }) = error.downcast_ref() else {
        return false;
    };

    match error
        .error
        .downcast_ref::<StreamableHttpError<reqwest::Error>>()
    {
        Some(
            StreamableHttpError::AuthRequired(_)
            | StreamableHttpError::InsufficientScope(_)
            | StreamableHttpError::Auth(
                AuthError::AuthorizationRequired | AuthError::TokenRefreshRejected(_),
            ),
        ) => true,
        Some(StreamableHttpError::UnexpectedServerResponse(said)) => said.starts_with("HTTP 401"),
        _ => false,
    }
}

fn redirect_choices(redirect_uri: &str) -> Vec<String> {
    let mut choices = vec![redirect_uri.to_owned()];

    if let Ok(mut url) = check_url(redirect_uri)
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

fn content_from_rmcp(content: ContentBlock) -> LocalMcpContent {
    match content {
        ContentBlock::Text(text) => LocalMcpContent::Text(text.text),
        ContentBlock::Image(image) => LocalMcpContent::Blob {
            uri: None,
            mime_type: Some(image.mime_type),
            data: image.data,
        },
        ContentBlock::Audio(audio) => LocalMcpContent::Blob {
            uri: None,
            mime_type: Some(audio.mime_type),
            data: audio.data,
        },
        ContentBlock::Resource(resource) => match resource.resource {
            ResourceContents::TextResourceContents { text, .. } => LocalMcpContent::Text(text),
            ResourceContents::BlobResourceContents {
                uri,
                mime_type,
                blob,
                ..
            } => LocalMcpContent::Blob {
                uri: Some(uri),
                mime_type,
                data: blob,
            },
            other => LocalMcpContent::Text(format!("{other:?}")),
        },
        other => LocalMcpContent::Text(format!("{other:?}")),
    }
}

async fn build_auth_manager(
    url: &str,
    client_id: &str,
    token: OAuthTokenResponse,
) -> anyhow::Result<AuthorizationManager> {
    let mut oauth_state = OAuthState::new(url, None).await?;
    oauth_state.set_credentials(client_id, token).await?;
    let mut mgr = oauth_state
        .into_authorization_manager()
        .context("stored sign-in cannot be used")?;
    let _ = mgr.configure_client(OAuthClientConfig::new(client_id, url));
    Ok(mgr)
}

fn access_token_of(token: &OAuthTokenResponse) -> Option<String> {
    serde_json::to_value(token)
        .ok()
        .and_then(|v| v.get("access_token")?.as_str().map(str::to_owned))
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Clone)]
struct LocalCredentialStore {
    manager: Arc<Manager>,
    server_id: String,
}

#[async_trait]
impl CredentialStore for LocalCredentialStore {
    async fn load(&self) -> std::result::Result<Option<StoredCredentials>, AuthError> {
        match self.manager.load_credentials(&self.server_id) {
            Some(value) if !value.is_null() => serde_json::from_value(value)
                .map(Some)
                .map_err(|e| AuthError::InternalError(e.to_string())),
            _ => Ok(None),
        }
    }

    async fn save(&self, credentials: StoredCredentials) -> std::result::Result<(), AuthError> {
        let value = serde_json::to_value(&credentials)
            .map_err(|e| AuthError::InternalError(e.to_string()))?;
        self.manager.save_credentials(&self.server_id, Some(value));
        Ok(())
    }

    async fn clear(&self) -> std::result::Result<(), AuthError> {
        self.manager.save_credentials(&self.server_id, None);
        Ok(())
    }
}

struct RefreshStore {
    inner: LocalCredentialStore,
    seed: Option<String>,
}

#[async_trait]
impl CredentialStore for RefreshStore {
    async fn load(&self) -> std::result::Result<Option<StoredCredentials>, AuthError> {
        self.inner.load().await
    }

    async fn save(&self, credentials: StoredCredentials) -> std::result::Result<(), AuthError> {
        let incoming = credentials
            .token_response
            .as_ref()
            .and_then(access_token_of);
        if incoming.is_some() && incoming == self.seed {
            return Ok(());
        }
        self.inner.save(credentials).await
    }

    async fn clear(&self) -> std::result::Result<(), AuthError> {
        Ok(())
    }
}

struct DesktopMcpClient(ClientConfig);

fn client_info() -> DesktopMcpClient {
    DesktopMcpClient(
        ClientConfig::new(
            ClientCapabilities::default(),
            Implementation::new("thingy-desktop", env!("CARGO_PKG_VERSION")),
        )
        .with_protocol_version(ProtocolVersion::LATEST_WITH_INITIALIZE),
    )
}

impl Service<RoleClient> for DesktopMcpClient {
    async fn handle_request(
        &self,
        request: ServerRequest,
        context: RequestContext<RoleClient>,
    ) -> std::result::Result<<RoleClient as ServiceRole>::Resp, ErrorData> {
        Service::<RoleClient>::handle_request(&self.0, request, context).await
    }

    async fn handle_notification(
        &self,
        notification: ServerNotification,
        context: NotificationContext<RoleClient>,
    ) -> std::result::Result<(), ErrorData> {
        Service::<RoleClient>::handle_notification(&self.0, notification, context).await
    }

    fn get_info(&self) -> ClientConfig {
        Service::<RoleClient>::get_info(&self.0)
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        let extras = EXTRA_PROTOCOL_VERSIONS
            .iter()
            .filter_map(|version| serde_json::from_value(serde_json::json!(version)).ok());
        let mut versions: Vec<ProtocolVersion> = ProtocolVersion::KNOWN_VERSIONS
            .iter()
            .cloned()
            .chain(extras)
            .collect();
        versions.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        Cow::Owned(versions)
    }
}
