//! Added servers the flashmind registry cannot reach: HTTP with custom
//! headers or basic auth, and stdio processes on the server or on the user's
//! Mac. Each connects with rmcp on first use, starts again once when it stops
//! mid-call, waits out a backoff after failing, and closes when idle.

use super::transport::{Auth, Stdio, Transport};
use crate::{
    AsyncMutex,
    protocol::{
        McpPlace, McpProcess,
        desktop::{Reply, Request, StdioEnv, read_frame, write_frame},
    },
    tools::server_shell,
};
use anyhow::{Context, Result, anyhow, bail};
use flashmind::tools::mcp::{
    McpBlob, McpContent, McpToolAnnotations, McpToolCallResult, McpToolDef,
};
use iroh::endpoint::Connection;
use rmcp::{
    ServiceExt,
    model::{
        CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, ContentBlock,
        Implementation, ResourceContents,
    },
    service::{Peer, RoleClient, RunningService},
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use secrecy::ExposeSecret;
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio as ProcessStdio,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite},
    process::Command,
    time::timeout,
};

/// How long connecting may take: starting a process, `npx` fetching its
/// package included.
const CONNECT_WAIT: Duration = Duration::from_secs(90);
/// The longest backoff after failures in a row.
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// The most of a process's standard error kept, from its end, to say why it
/// stopped.
const STDERR_TAIL: usize = 2000;

/// Where to reach an added server directly.
#[derive(Clone, Debug)]
pub(crate) enum Target {
    Http { url: String, auth: Auth },
    Stdio(Stdio),
}

impl Target {
    /// The direct target of `transport` at `url`, `None` when the registry
    /// reaches it.
    pub(crate) fn of(transport: &Transport, url: &str) -> Option<Self> {
        if transport.via_registry() {
            return None;
        }

        Some(match transport {
            Transport::Http { auth } => Target::Http {
                url: url.to_owned(),
                auth: auth.clone(),
            },
            Transport::Stdio(stdio) => Target::Stdio(stdio.clone()),
        })
    }

    pub(crate) fn is_stdio(&self) -> bool {
        matches!(self, Target::Stdio(_))
    }
}

/// How a server is reached when it connects: the user's Mac, when one is
/// linked now.
pub(crate) type MacLink = Option<Connection>;

type Service = RunningService<RoleClient, ClientConfig>;

pub(crate) struct Live {
    service: Service,
    last_used: Instant,
    /// The end of the process's standard error, for a server-run process.
    stderr: Option<Arc<Mutex<String>>>,
}

/// A server's connection, and how its last tries went.
#[derive(Default)]
struct Slot {
    live: Option<Live>,
    failures: u32,
    failed_at: Option<Instant>,
    reason: Option<String>,
}

/// One user's direct connections, by server name.
#[derive(Default)]
pub(crate) struct Direct {
    slots: Mutex<HashMap<String, Arc<AsyncMutex<Slot>>>>,
    /// What each server's process is doing, for the app, read without waiting
    /// on a call under way.
    states: Mutex<HashMap<String, McpProcess>>,
}

/// What a server offered when it connected: its tools, and what its author says about using it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Offered {
    pub(crate) tools: Vec<McpToolDef>,
    /// The `instructions` of its `initialize` result, as it sent them.
    pub(crate) instructions: Option<String>,
}

impl Direct {
    /// Connects `name` again from scratch and lists its tools.
    pub(crate) async fn connect(
        &self,
        name: &str,
        target: &Target,
        mac: MacLink,
    ) -> Result<Offered> {
        let slot = self.slot(name);
        let mut slot = slot.lock().await;
        drop_live(&mut slot).await;
        slot.failures = 0;
        slot.failed_at = None;
        let peer = self.start(name, &mut slot, target, mac).await?;
        let instructions = peer
            .peer_info()
            .and_then(|info| info.instructions.clone())
            .filter(|text| !text.trim().is_empty());

        Ok(Offered {
            tools: list(&peer).await?,
            instructions,
        })
    }

    /// Calls `tool` on `name`, starting it when it is not running, and once
    /// more when it stopped during the call.
    pub(crate) async fn call(
        &self,
        name: &str,
        target: &Target,
        mac: impl Fn() -> MacLink,
        tool: &str,
        args: Value,
    ) -> Result<McpToolCallResult> {
        let args = match args {
            Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        let params = CallToolRequestParams::new(tool.to_owned()).with_arguments(args);
        let peer = self.peer(name, target, mac()).await?;

        match peer.call_tool(params.clone()).await {
            Ok(result) => {
                self.touch(name).await;
                Ok(call_result(result))
            }
            Err(error) if peer.is_transport_closed() => {
                let reason = self.stopped(name).await;
                log::warn!("mcp: {name} stopped during a call, starting it again: {reason}");
                let peer = self.peer(name, target, mac()).await?;
                let result = peer
                    .call_tool(params)
                    .await
                    .with_context(|| format!("tools/call failed for '{tool}' ({error})"))?;
                self.touch(name).await;
                Ok(call_result(result))
            }
            Err(error) => Err(anyhow!(error).context(format!("tools/call failed for '{tool}'"))),
        }
    }

    /// Closes `name`'s connection and forgets how it went.
    pub(crate) async fn close(&self, name: &str) {
        let slot = self.slots().remove(name);
        self.states().remove(name);

        if let Some(slot) = slot {
            drop_live(&mut *slot.lock().await).await;
        }
    }

    /// What `name`'s process is doing.
    pub(crate) fn process(&self, name: &str) -> McpProcess {
        self.states()
            .get(name)
            .cloned()
            .unwrap_or(McpProcess::Stopped)
    }

    /// Closes connections unused for `idle`; they start again on the next call.
    pub(crate) async fn reap_idle(&self, idle: Duration) {
        let slots: Vec<(String, Arc<AsyncMutex<Slot>>)> = self
            .slots()
            .iter()
            .map(|(name, slot)| (name.clone(), slot.clone()))
            .collect();

        for (name, slot) in slots {
            // A slot busy with a call is in use.
            let Ok(mut slot) = slot.try_lock() else {
                continue;
            };

            if slot
                .live
                .as_ref()
                .is_some_and(|live| live.last_used.elapsed() >= idle)
            {
                log::info!("mcp: closing idle server {name}");
                drop_live(&mut slot).await;
                self.set_state(&name, McpProcess::Stopped);
            }
        }
    }

    /// A running peer of `name`, starting it when it is not running.
    async fn peer(&self, name: &str, target: &Target, mac: MacLink) -> Result<Peer<RoleClient>> {
        let slot = self.slot(name);
        let mut slot = slot.lock().await;

        if let Some(live) = &mut slot.live {
            if !live.service.is_closed() {
                live.last_used = Instant::now();
                return Ok(live.service.peer().clone());
            }

            // It stopped while idle: it starts again at once, as after a crash mid-call.
            let reason = stopped_reason(live);
            log::info!("mcp: {name} stopped while idle, starting it again: {reason}");
            drop_live(&mut slot).await;
            self.set_state(name, McpProcess::Failed { reason });
        }

        if let Some(wait) = backoff_left(&slot) {
            let reason = slot.reason.clone().unwrap_or_default();
            bail!(
                "{reason} Thingy tries it again in {} seconds.",
                wait.as_secs().max(1)
            );
        }

        self.start(name, &mut slot, target, mac).await
    }

    /// Starts `target` into `slot`, keeping how it failed.
    async fn start(
        &self,
        name: &str,
        slot: &mut Slot,
        target: &Target,
        mac: MacLink,
    ) -> Result<Peer<RoleClient>> {
        match timeout(CONNECT_WAIT, open(target, mac)).await {
            Ok(Ok(live)) => {
                let peer = live.service.peer().clone();
                slot.live = Some(live);
                slot.failures = 0;
                slot.failed_at = None;
                slot.reason = None;

                if target.is_stdio() {
                    self.set_state(name, McpProcess::Running);
                }

                Ok(peer)
            }
            Ok(Err(error)) => {
                let reason = format!("{error:#}");
                note_failure(slot, reason.clone());
                self.failed(name, target, reason);
                Err(error)
            }
            Err(_) => {
                let reason = "It did not start in time.".to_owned();
                note_failure(slot, reason.clone());
                self.failed(name, target, reason.clone());
                Err(anyhow!(reason))
            }
        }
    }

    /// Notes that `name` stopped by itself, and why.
    async fn stopped(&self, name: &str) -> String {
        let slot = self.slot(name);
        let mut slot = slot.lock().await;
        let reason = slot
            .live
            .as_ref()
            .map(stopped_reason)
            .unwrap_or_else(|| "It stopped.".to_owned());
        drop_live(&mut slot).await;
        // A first stop starts again at once; the backoff counts from the next.
        slot.reason = Some(reason.clone());
        self.set_state(
            name,
            McpProcess::Failed {
                reason: reason.clone(),
            },
        );
        reason
    }

    async fn touch(&self, name: &str) {
        if let Some(live) = &mut self.slot(name).lock().await.live {
            live.last_used = Instant::now();
        }
    }

    fn failed(&self, name: &str, target: &Target, reason: String) {
        if target.is_stdio() {
            self.set_state(name, McpProcess::Failed { reason });
        }
    }

    fn slot(&self, name: &str) -> Arc<AsyncMutex<Slot>> {
        self.slots().entry(name.to_owned()).or_default().clone()
    }

    fn set_state(&self, name: &str, state: McpProcess) {
        self.states().insert(name.to_owned(), state);
    }

    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<AsyncMutex<Slot>>>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn states(&self) -> std::sync::MutexGuard<'_, HashMap<String, McpProcess>> {
        self.states.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn note_failure(slot: &mut Slot, reason: String) {
    slot.failures = slot.failures.saturating_add(1);
    slot.failed_at = Some(Instant::now());
    slot.reason = Some(reason);
}

/// How long until `slot` may try again after failing: 2s, 4s, 8s and so on
/// after each failure in a row, up to `MAX_BACKOFF`.
fn backoff_left(slot: &Slot) -> Option<Duration> {
    let failed_at = slot.failed_at?;
    let backoff = backoff(slot.failures);
    backoff
        .checked_sub(failed_at.elapsed())
        .filter(|left| !left.is_zero())
}

pub(crate) fn backoff(failures: u32) -> Duration {
    if failures == 0 {
        return Duration::ZERO;
    }

    let secs = 2u64.saturating_pow(failures.min(16));
    Duration::from_secs(secs).min(MAX_BACKOFF)
}

fn stopped_reason(live: &Live) -> String {
    let said = live
        .stderr
        .as_ref()
        .map(|tail| tail.lock().unwrap_or_else(PoisonError::into_inner).clone())
        .unwrap_or_default();
    let said = said.trim();

    if said.is_empty() {
        "It stopped.".to_owned()
    } else {
        format!("It stopped. It said: {said}")
    }
}

async fn drop_live(slot: &mut Slot) {
    if let Some(live) = slot.live.take() {
        let _ = live.service.cancel().await;
    }
}

fn client() -> ClientConfig {
    ClientConfig::new(
        ClientCapabilities::default(),
        Implementation::new("thingy", env!("CARGO_PKG_VERSION")),
    )
}

/// Connects to `target`.
async fn open(target: &Target, mac: MacLink) -> Result<Live> {
    match target {
        Target::Http { url, auth } => {
            let headers = auth.headers().map_err(|error| anyhow!("{error}"))?;
            let http = reqwest::Client::builder()
                .default_headers(headers)
                .build()
                .context("could not build the HTTP client")?;
            let config = StreamableHttpClientTransportConfig::with_uri(url.as_str());
            let transport = StreamableHttpClientTransport::with_client(http, config);
            let service = client()
                .serve(transport)
                .await
                .context("MCP connect failed")?;
            Ok(Live {
                service,
                last_used: Instant::now(),
                stderr: None,
            })
        }
        Target::Stdio(stdio) => match stdio.place {
            McpPlace::Mac => open_on_mac(stdio, mac).await,
            McpPlace::Server => match server_dir() {
                Some(dir) => open_here(stdio, &dir).await,
                None => bail!(
                    "This Thingy server cannot run commands, so it cannot start this server. \
                     Run it on the Mac instead."
                ),
            },
            McpPlace::Unknown => bail!("This server runs in a place this Thingy does not know."),
        },
    }
}

/// Whether this server can start stdio servers of its own.
pub(crate) fn runs_commands() -> bool {
    server_dir().is_some()
}

/// Where server-run processes start: the workspace, only inside the server's container. Tests
/// start theirs in the temporary folder.
fn server_dir() -> Option<PathBuf> {
    if server_shell::available() {
        return Some(PathBuf::from(server_shell::WORKSPACE));
    }

    cfg!(test).then(std::env::temp_dir)
}

/// Starts `stdio` on this machine in `cwd`, with only the environment a
/// server command gets and the server's own variables.
async fn open_here(stdio: &Stdio, cwd: &Path) -> Result<Live> {
    let home = server_shell::command_env()
        .into_iter()
        .find_map(|(name, value)| (name == "HOME").then_some(value));
    let mut command = Command::new(&stdio.command);
    command
        .args(
            stdio
                .args
                .iter()
                .map(|arg| expand_home(arg, home.as_deref())),
        )
        .current_dir(cwd)
        .env_clear()
        .envs(server_shell::command_env())
        .envs(
            stdio
                .env
                .iter()
                .map(|var| (var.name.as_str(), var.value.expose_secret())),
        )
        .kill_on_drop(true);
    let (process, stderr) = TokioChildProcess::builder(command)
        .stderr(ProcessStdio::piped())
        .spawn()
        .map_err(|error| anyhow!("{} could not start: {error}", stdio.command))?;
    let tail = Arc::new(Mutex::new(String::new()));

    if let Some(stderr) = stderr {
        tokio::spawn(keep_tail(stderr, tail.clone()));
    }

    let service = match client().serve(process).await {
        Ok(service) => service,
        Err(error) => {
            // The process is gone by now, or going: give its output a moment.
            tokio::time::sleep(Duration::from_millis(200)).await;
            let said = tail.lock().unwrap_or_else(PoisonError::into_inner).clone();
            let said = said.trim();

            if said.is_empty() {
                bail!("It did not answer as an MCP server: {error}");
            }

            bail!("It did not answer as an MCP server. It said: {said}");
        }
    };

    Ok(Live {
        service,
        last_used: Instant::now(),
        stderr: Some(tail),
    })
}

/// `word` with a leading `~` read as `home`, as a shell would.
fn expand_home(word: &str, home: Option<&str>) -> String {
    match (word.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_owned(),
        (Some(rest), Some(home)) if rest.starts_with('/') => format!("{home}{rest}"),
        _ => word.to_owned(),
    }
}

/// Keeps the end of what `stream` writes in `tail`.
async fn keep_tail(mut stream: impl AsyncRead + Unpin, tail: Arc<Mutex<String>>) {
    let mut buffer = [0u8; 1024];

    while let Ok(read) = stream.read(&mut buffer).await {
        if read == 0 {
            break;
        }

        let mut kept = tail.lock().unwrap_or_else(PoisonError::into_inner);
        kept.push_str(&String::from_utf8_lossy(&buffer[..read]));

        if kept.len() > STDERR_TAIL {
            let mut cut = kept.len() - STDERR_TAIL;
            while !kept.is_char_boundary(cut) {
                cut += 1;
            }
            kept.drain(..cut);
        }
    }
}

/// Why a Mac-run server cannot start without a linked Mac.
pub(crate) const MAC_NOT_LINKED: &str = "This server runs on the user's Mac, and the Mac is not \
     linked to Thingy right now. Tell the user to open Thingy on their Mac and try again.";

/// Starts `stdio` on the user's Mac over a stream of its own, which then
/// carries the server's JSON-RPC as it is.
async fn open_on_mac(stdio: &Stdio, mac: MacLink) -> Result<Live> {
    let Some(connection) = mac else {
        bail!(MAC_NOT_LINKED);
    };
    let (send, recv) = connection
        .open_bi()
        .await
        .map_err(|error| anyhow!("Thingy could not reach the Mac: {error}"))?;
    start_bridged(send, recv, stdio).await
}

/// Asks the Mac on `send` and `recv` to start `stdio`, then speaks MCP over them.
pub(crate) async fn start_bridged(
    mut send: impl AsyncWrite + Unpin + Send + 'static,
    mut recv: impl AsyncRead + Unpin + Send + 'static,
    stdio: &Stdio,
) -> Result<Live> {
    let request = Request::McpStdio {
        command: stdio.command.clone(),
        args: stdio.args.clone(),
        env: StdioEnv(
            stdio
                .env
                .iter()
                .map(|var| (var.name.clone(), var.value.expose_secret().to_owned()))
                .collect(),
        ),
    };
    write_frame(&mut send, &request)
        .await
        .map_err(|error| anyhow!("Thingy could not reach the Mac: {error}"))?;

    match read_frame::<Reply>(&mut recv).await {
        Ok(Some(Reply::Done { .. })) => {}
        Ok(Some(Reply::Failed { reason, .. })) => bail!("{reason}"),
        Ok(Some(other)) => bail!("The Mac answered with {other:?}."),
        Ok(None) | Err(_) => bail!(
            "Thingy on the Mac could not start it. Tell the user to update Thingy on their Mac."
        ),
    }

    let service = client()
        .serve((recv, send))
        .await
        .map_err(|error| anyhow!("It did not answer as an MCP server on the Mac: {error}"))?;
    Ok(Live {
        service,
        last_used: Instant::now(),
        stderr: None,
    })
}

async fn list(peer: &Peer<RoleClient>) -> Result<Vec<McpToolDef>> {
    let tools = peer
        .list_all_tools()
        .await
        .context("failed to list tools")?;
    Ok(tools.iter().map(tool_def).collect())
}

/// Lists the tools of a connection a test started itself.
#[cfg(test)]
pub(crate) async fn list_live(live: &Live) -> Result<Vec<McpToolDef>> {
    list(live.service.peer()).await
}

/// The server's tool as flashmind's registry keeps it.
fn tool_def(tool: &rmcp::model::Tool) -> McpToolDef {
    let said = tool.annotations.as_ref();
    McpToolDef {
        name: tool.name.to_string(),
        description: tool.description.as_ref().map(|d| d.to_string()),
        input_schema: serde_json::to_value(&*tool.input_schema).unwrap_or_default(),
        annotations: McpToolAnnotations {
            title: tool
                .title
                .clone()
                .or_else(|| said.and_then(|said| said.title.clone())),
            read_only_hint: said.and_then(|said| said.read_only_hint),
            destructive_hint: said.and_then(|said| said.destructive_hint),
            idempotent_hint: said.and_then(|said| said.idempotent_hint),
            open_world_hint: said.and_then(|said| said.open_world_hint),
        },
    }
}

/// A call's result as flashmind's registry gives it: files keep their bytes
/// out of the text.
fn call_result(result: CallToolResult) -> McpToolCallResult {
    let blob = |uri, mime_type, data| {
        McpContent::Blob(McpBlob {
            uri,
            mime_type,
            data,
        })
    };
    let content = result
        .content
        .into_iter()
        .map(|content| match content {
            ContentBlock::Text(text) => McpContent::Text(text.text),
            ContentBlock::Image(image) => blob(None, Some(image.mime_type), image.data),
            ContentBlock::Audio(audio) => blob(None, Some(audio.mime_type), audio.data),
            ContentBlock::Resource(resource) => match resource.resource {
                ResourceContents::TextResourceContents { text, .. } => McpContent::Text(text),
                ResourceContents::BlobResourceContents {
                    uri,
                    mime_type,
                    blob: data,
                    ..
                } => blob(Some(uri), mime_type, data),
                other => McpContent::Other(format!("{other:?}")),
            },
            other => McpContent::Other(format!("{other:?}")),
        })
        .collect();
    McpToolCallResult {
        content,
        is_error: result.is_error.unwrap_or(false),
    }
}

#[cfg(test)]
#[path = "../../tests/apps_custom_mcp_direct.rs"]
pub(crate) mod tests;
