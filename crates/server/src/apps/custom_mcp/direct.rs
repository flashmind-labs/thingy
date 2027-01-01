//! Supervise custom HTTP and stdio connections while Flashmind handles MCP.
//! Each slot owns one connection and any local child behind it.

use super::{
    IDLE,
    hosted::Hosted,
    transport::{Auth, Computer, EnvVar, SavedProxy, Stdio, Transport},
};
use crate::{
    account::{
        credentials::CredentialKey,
        user::{User, UserKey},
    },
    apps::{
        rayfish::Rayfish,
        tailscale::{Tailscale, Tunnel},
    },
    protocol::{
        McpPlace, McpProcess,
        desktop::{Reply, Request, StdioEnv, read_frame, write_frame},
    },
    store::Store,
    tools::server_shell,
    vault::Lease,
};
use anyhow::{Context, Result, anyhow, bail};
use flashmind::core::CancellationToken;
use flashmind::tools::mcp::{
    McpConfigProvider, McpRegistry, McpServerConfig, McpToolCallResult, McpToolDef, McpTransport,
};
use futures::{FutureExt, future::BoxFuture};
use iroh::endpoint::Connection;
use reqwest::{ClientBuilder, redirect};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio as ProcessStdio,
    sync::{Arc, Mutex, PoisonError, Weak},
    time::{Duration, Instant},
};
use thingy_proto::owner::Owner;
use thingy_terminal::Scrubber;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite},
    process::Command,
    time::{sleep, timeout},
};

/// How long connecting may take: starting a process, `npx` fetching its
/// package included.
const CONNECT_WAIT: Duration = Duration::from_secs(90);
/// The longest backoff after failures in a row.
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// The most of a process's standard error kept, from its end, for its log.
const LOG_TAIL: usize = 16_000;
/// The most of it told, from its end, to say why the process stopped.
const SAID_TAIL: usize = 2000;

/// The end of what a process wrote to its standard error.
type Tail = Arc<Mutex<String>>;

#[derive(Clone, Debug)]
pub(crate) enum Proxy {
    Environment(String),
    Saved(secrecy::SecretString),
    Rayfish(Arc<Rayfish>),
    Tailscale(Arc<Tailscale>),
}

/// The user's private networks, for servers on one.
#[derive(Clone, Debug)]
pub(crate) struct Networks {
    pub(crate) rayfish: Arc<Rayfish>,
    pub(crate) tailscale: Arc<Tailscale>,
}

/// Where to reach an added server directly.
#[derive(Clone, Debug)]
pub(crate) enum Target {
    Http {
        url: String,
        auth: Auth,
        proxy: Option<Proxy>,
    },
    Stdio(Stdio),
    /// One this server runs for `owner`, whose secrets it uses.
    Hosted {
        hosted: Hosted,
        owner: Weak<User>,
    },
}

impl Target {
    /// The direct target of `transport` at `url`, `None` when the registry
    /// reaches it. `networks` are `owner`'s, for a server on one.
    pub(crate) fn of(
        server: &str,
        transport: &Transport,
        url: &str,
        networks: &Networks,
        owner: &Weak<User>,
    ) -> Option<Self> {
        let proxy = super::proxy_key(server)
            .map(Proxy::Environment)
            .or_else(|| {
                Some(match transport.proxy()? {
                    SavedProxy::Url(url) => Proxy::Saved(url.clone()),
                    SavedProxy::Rayfish => Proxy::Rayfish(networks.rayfish.clone()),
                    SavedProxy::Tailscale => Proxy::Tailscale(networks.tailscale.clone()),
                })
            });

        if proxy.is_none() && transport.via_registry() {
            return None;
        }

        Some(match transport {
            Transport::Http { auth, .. } => Target::Http {
                url: url.to_owned(),
                auth: auth.clone(),
                proxy,
            },
            Transport::Stdio(stdio) => Target::Stdio(stdio.clone()),
            Transport::Hosted(hosted) => Target::Hosted {
                hosted: hosted.clone(),
                owner: owner.clone(),
            },
        })
    }

    /// What the limits of its host are counted on. A name on a
    /// private network is a machine of one user's, and another user's of that
    /// name is not it.
    pub(crate) fn limited_by(&self, user: &str) -> String {
        match self {
            Target::Http {
                url,
                proxy: Some(Proxy::Rayfish(_) | Proxy::Tailscale(_)),
                ..
            } => format!("{user}@{}", super::host_of(url)),
            Target::Http { url, .. } => super::host_of(url),
            Target::Stdio(_) | Target::Hosted { .. } => String::new(),
        }
    }

    /// The user's computer it runs on, when it has one of its own.
    pub(crate) fn computer(&self) -> Option<&Computer> {
        match self {
            Target::Stdio(stdio) => stdio.computer.as_ref(),
            Target::Http { .. } | Target::Hosted { .. } => None,
        }
    }

    pub(crate) fn is_stdio(&self) -> bool {
        matches!(self, Target::Stdio(_) | Target::Hosted { .. })
    }
}

/// Which version of a package `npx` or `uvx` starts, when the user pinned none.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Versions {
    /// The newest published one.
    Newest,
    /// The one fetched last, without asking the registry, so a call starts fast.
    Cached,
}

/// How a server is reached when it connects: the user's computer it runs on,
/// when that one is linked now.
pub(crate) type MacLink = Option<Connection>;

/// Flashmind normally retries failed calls by opening another connection.
/// A tool may already have acted, so only a new request can start a new session.
struct SingleConnection(Mutex<Option<McpTransport>>);

#[async_trait::async_trait]
impl McpConfigProvider for SingleConnection {
    async fn connect_transport(&self, _: &McpServerConfig) -> Result<Option<McpTransport>> {
        let transport = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .context("The connection failed. Check whether the tool ran before retrying.")?;
        Ok(Some(transport))
    }

    async fn list_configs(&self) -> Result<Vec<McpServerConfig>> {
        Ok(Vec::new())
    }

    async fn save_config(&self, _: &McpServerConfig) -> Result<()> {
        Ok(())
    }

    async fn delete_config(&self, _: &str) -> Result<()> {
        Ok(())
    }

    async fn load_credentials(&self, _: &str) -> Result<Option<Value>> {
        Ok(None)
    }

    async fn save_credentials(&self, _: &str, _: &Value) -> Result<()> {
        bail!("Custom connections manage their own credentials")
    }
}

struct Live {
    registry: McpRegistry,
    offered: Offered,
    /// When it opened, which tells it from a later connection of the same server.
    started: Instant,
    last_used: Instant,
    /// Whether a process runs behind it, whose state the app shows.
    stdio: bool,
    child: Option<tokio::process::Child>,
    stderr: Option<Tail>,
    /// The secrets its process uses, live for as long as it runs.
    _lease: Option<Lease>,
    /// The secrets its process got as they are, and the mark that hides each.
    given: Vec<(String, SecretString)>,
    /// The Rayfish it goes through, and where its proxy listened then.
    rayfish: Option<(Arc<Rayfish>, String)>,
    /// The way over the user's tailnet, open for as long as this is.
    tunnel: Option<Tunnel>,
}

impl Live {
    /// Whether what it goes through is gone: Rayfish started again, and listens
    /// somewhere else, or the user signed out of Tailscale.
    fn cut_off(&self) -> bool {
        let moved = self
            .rayfish
            .as_ref()
            .is_some_and(|(rayfish, address)| rayfish.address().as_ref() != Some(address));

        moved || self.tunnel.as_ref().is_some_and(Tunnel::closed)
    }

    async fn new(name: &str, transport: McpTransport) -> Result<Self> {
        let provider = Arc::new(SingleConnection(Mutex::new(Some(transport))));
        let registry = McpRegistry::new(provider, None);
        registry
            .add(McpServerConfig {
                name: name.to_owned(),
                ..Default::default()
            })
            .await?;
        let tools = registry.reconnect(name).await?;
        let instructions = registry
            .get_config(name)
            .await
            .and_then(|config| config.instructions);

        let now = Instant::now();

        Ok(Self {
            registry,
            offered: Offered {
                tools,
                instructions,
            },
            started: now,
            last_used: now,
            stdio: false,
            child: None,
            stderr: None,
            _lease: None,
            given: Vec::new(),
            rayfish: None,
            tunnel: None,
        })
    }
}

/// A server and what waits to use it, one call at a time.
#[derive(Default)]
struct Server {
    slot: Owner<Slot>,
    /// Cancelled once the server is closed, which ends its calls.
    closed: CancellationToken,
}

impl Server {
    /// Runs `job` once the calls before it are done, unless the server is closed first.
    async fn run<T, F>(&self, job: F) -> Result<T>
    where
        T: Send + 'static,
        F: for<'a> FnOnce(&'a mut Slot) -> BoxFuture<'a, Result<T>> + Send + 'static,
    {
        let closed = self.closed.clone();
        self.slot
            .run(move |slot| {
                async move {
                    tokio::select! {
                        biased;
                        () = closed.cancelled() => Err(anyhow!("The server was disconnected.")),
                        done = job(slot) => done,
                    }
                }
                .boxed()
            })
            .await
    }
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
    /// Whose saved secrets stdio servers may get; `None` gives none.
    owner: Option<SecretOwner>,
    servers: Mutex<HashMap<String, Arc<Server>>>,
    /// What each server's process is doing, for the app, read without waiting
    /// on a call under way.
    states: Mutex<HashMap<String, McpProcess>>,
    /// What each server's last process on this machine wrote, kept after it ends.
    logs: Mutex<HashMap<String, Tail>>,
}

/// Reads one user's saved secrets.
pub(crate) struct SecretOwner {
    pub(crate) store: Store,
    pub(crate) user: UserKey,
    pub(crate) key: Arc<CredentialKey>,
}

/// What a server offered when it connected: its tools, and what its author says about using it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Offered {
    pub(crate) tools: Vec<McpToolDef>,
    /// The `instructions` of its `initialize` result, as it sent them.
    pub(crate) instructions: Option<String>,
}

impl Direct {
    pub(crate) fn new(owner: SecretOwner) -> Self {
        Self {
            owner: Some(owner),
            ..Self::default()
        }
    }

    /// Opens `target`, giving a stdio server the saved secrets it names, as
    /// they are now. No error says a value.
    async fn open_with_secrets(
        &self,
        name: &str,
        target: &Target,
        mac: MacLink,
        tail: Tail,
        versions: Versions,
    ) -> Result<Live> {
        let Target::Stdio(stdio) = target else {
            return open(name, target, mac, tail, versions).await;
        };

        if stdio.secrets.is_empty() {
            return open(name, target, mac, tail, versions).await;
        }

        let owner = self
            .owner
            .as_ref()
            .context("Secrets are not available here.")?;
        let saved = owner.store.open_secrets(&owner.user, &owner.key).await?;
        let mut stdio = stdio.clone();
        let mut given = Vec::new();

        for wanted in &stdio.secrets {
            let secret = saved
                .iter()
                .find(|secret| &secret.name == wanted)
                .with_context(|| {
                    format!("There is no secret named {wanted}. Add it in Settings > Secrets.")
                })?;
            stdio.env.push(EnvVar {
                name: wanted.to_string(),
                value: secret.value.clone(),
            });
            given.push((format!("[SECRET:{wanted}]"), secret.value.clone()));
        }

        match open(name, &Target::Stdio(stdio), mac, tail, versions).await {
            Ok(mut live) => {
                live.given = given;
                Ok(live)
            }
            Err(error) => Err(anyhow!(hide(&format!("{error:#}"), &given))),
        }
    }

    /// Connects `name` again from scratch and lists its tools.
    pub(crate) async fn connect(
        self: &Arc<Self>,
        name: &str,
        target: &Target,
        mac: MacLink,
    ) -> Result<Offered> {
        let (this, target) = (self.clone(), target.clone());
        let server = self.server(name);
        let name = name.to_owned();
        server
            .run(move |slot| {
                async move {
                    drop_live(slot).await;
                    slot.failures = 0;
                    slot.failed_at = None;
                    this.start(&name, slot, &target, mac, Versions::Newest)
                        .await
                }
                .boxed()
            })
            .await
    }

    pub(crate) async fn call(
        self: &Arc<Self>,
        name: &str,
        target: &Target,
        mac: impl FnOnce() -> MacLink + Send + 'static,
        tool: &str,
        args: Value,
    ) -> Result<McpToolCallResult> {
        let (this, target, tool) = (self.clone(), target.clone(), tool.to_owned());
        let server = self.server(name);
        let name = name.to_owned();
        server
            .run(move |slot| {
                async move { this.call_in(slot, &name, &target, mac, &tool, args).await }.boxed()
            })
            .await
    }

    async fn call_in(
        self: &Arc<Self>,
        slot: &mut Slot,
        name: &str,
        target: &Target,
        mac: impl FnOnce() -> MacLink,
        tool: &str,
        args: Value,
    ) -> Result<McpToolCallResult> {
        if let Some(child) = slot.live.as_mut().and_then(|live| live.child.as_mut())
            && child.try_wait()?.is_some()
        {
            drop_live(slot).await;
        }

        if slot.live.as_ref().is_some_and(Live::cut_off) {
            drop_live(slot).await;
        }

        if slot.live.is_none() {
            if let Some(wait) = backoff_left(slot) {
                let reason = slot.reason.clone().unwrap_or_default();
                bail!(
                    "{reason} Thingy tries it again in {} seconds.",
                    wait.as_secs().max(1)
                );
            }

            self.start(name, slot, target, mac(), Versions::Cached)
                .await?;
        }

        let live = slot.live.as_mut().context("MCP connection missing")?;
        let result = live.registry.call_tool(name, tool, args).await;
        live.last_used = Instant::now();

        match result {
            Ok(result) => Ok(result),
            Err(error) => {
                let reason = stopped_reason(live);
                let said = hide(&format!("{error:#}"), &live.given);
                drop_live(slot).await;
                self.failed(name, target, reason.clone());
                Err(anyhow!("tools/call failed for '{tool}'. {reason}: {said}"))
            }
        }
    }

    /// Closes `name`'s connection, ending the calls on it, and forgets how it went.
    pub(crate) async fn close(&self, name: &str) {
        let server = self.servers().remove(name);

        if let Some(server) = server {
            server.closed.cancel();
            server.slot.run(|slot| drop_live(slot).boxed()).await;
        }

        // Unless it was connected again meanwhile.
        if !self.servers().contains_key(name) {
            self.states().remove(name);
            self.logs().remove(name);
        }
    }

    /// What `name`'s process is doing.
    pub(crate) fn process(&self, name: &str) -> McpProcess {
        self.states()
            .get(name)
            .cloned()
            .unwrap_or(McpProcess::Stopped)
    }

    /// The end of what `name`'s last process on this machine wrote to its standard error.
    pub(crate) fn log(&self, name: &str) -> Option<String> {
        let tail = self.logs().get(name).cloned()?;
        let text = tail.lock().unwrap_or_else(PoisonError::into_inner).clone();
        Some(text)
    }

    /// Closes the connection `name` opened at `started` once unused for `IDLE`; the next call
    /// starts it again.
    fn close_when_idle(self: &Arc<Self>, name: &str, started: Instant) {
        let direct = Arc::downgrade(self);
        let name = name.to_owned();

        tokio::spawn(async move {
            let mut wait = IDLE;

            loop {
                sleep(wait).await;

                let Some(direct) = direct.upgrade() else {
                    return;
                };
                let Some(server) = direct.servers().get(&name).cloned() else {
                    return;
                };
                let name = name.clone();
                // Waits for a call under way, which counts as use.
                let left = server.run(move |slot| {
                    async move { Ok(direct.close_idle(slot, &name, started).await) }.boxed()
                });

                match left.await {
                    Ok(Some(left)) => wait = left,
                    Ok(None) | Err(_) => return,
                }
            }
        });
    }

    /// Closes the connection opened at `started` if it was not used for `IDLE`; how long it still
    /// has otherwise, and `None` once it is closed.
    async fn close_idle(&self, slot: &mut Slot, name: &str, started: Instant) -> Option<Duration> {
        // A connection opened since has its own task.
        let live = slot.live.as_ref().filter(|live| live.started == started)?;
        let left = IDLE.saturating_sub(live.last_used.elapsed());

        if !left.is_zero() {
            return Some(left);
        }

        log::info!("mcp: closing idle server {name}");
        let stdio = live.stdio;
        drop_live(slot).await;

        if stdio {
            self.set_state(name, McpProcess::Stopped);
        }

        None
    }

    /// Starts `target` into `slot`, keeping how it failed.
    async fn start(
        self: &Arc<Self>,
        name: &str,
        slot: &mut Slot,
        target: &Target,
        mac: MacLink,
        versions: Versions,
    ) -> Result<Offered> {
        let tail = Tail::default();
        self.logs().insert(name.to_owned(), tail.clone());

        match timeout(
            CONNECT_WAIT,
            self.open_with_secrets(name, target, mac, tail, versions),
        )
        .await
        {
            Ok(Ok(mut live)) => {
                let offered = std::mem::take(&mut live.offered);
                live.stdio = target.is_stdio();
                self.close_when_idle(name, live.started);
                slot.live = Some(live);
                slot.failures = 0;
                slot.failed_at = None;
                slot.reason = None;

                if target.is_stdio() {
                    self.set_state(name, McpProcess::Running);
                }

                Ok(offered)
            }
            // Nothing was tried: the machine is not at fault, and the next
            // call may find the network ready.
            Ok(Err(error)) if super::network_error(&error).is_some() => Err(error),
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

    fn failed(&self, name: &str, target: &Target, reason: String) {
        if target.is_stdio() {
            self.set_state(name, McpProcess::Failed { reason });
        }
    }

    fn server(&self, name: &str) -> Arc<Server> {
        self.servers().entry(name.to_owned()).or_default().clone()
    }

    fn set_state(&self, name: &str, state: McpProcess) {
        self.states().insert(name.to_owned(), state);
    }

    fn servers(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Server>>> {
        self.servers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn logs(&self) -> std::sync::MutexGuard<'_, HashMap<String, Tail>> {
        self.logs.lock().unwrap_or_else(PoisonError::into_inner)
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
    let said = live.stderr.as_ref().map(said_last).unwrap_or_default();

    if said.is_empty() {
        "It stopped.".to_owned()
    } else {
        format!("It stopped. It said: {}", hide(&said, &live.given))
    }
}

/// The last words of `tail`, short enough to tell.
fn said_last(tail: &Tail) -> String {
    let text = tail.lock().unwrap_or_else(PoisonError::into_inner);
    let mut start = text.len().saturating_sub(SAID_TAIL);

    while !text.is_char_boundary(start) {
        start += 1;
    }

    text[start..].trim().to_owned()
}

/// `text` with each given secret's value as its mark.
fn hide(text: &str, given: &[(String, SecretString)]) -> String {
    Scrubber::named(given.iter().map(|(mark, value)| (mark.as_str(), value)))
        .scrub(text)
        .into_owned()
}

async fn drop_live(slot: &mut Slot) {
    if let Some(live) = slot.live.take() {
        live.registry.shutdown_all().await;
    }
}

pub(super) fn parse_proxy(value: &str) -> Result<reqwest::Proxy> {
    let invalid = || anyhow!("Expected an HTTP, HTTPS or SOCKS5h proxy URL");
    let url = reqwest::Url::parse(value).map_err(|_| invalid())?;

    if !matches!(url.scheme(), "http" | "https" | "socks5h") || url.host().is_none() {
        return Err(invalid());
    }

    reqwest::Proxy::all(url).map_err(|_| invalid())
}

/// `builder` with every connection through `tunnel`. It leads to one machine
/// and port, so a redirect to another is not followed.
pub(super) fn through(builder: ClientBuilder, tunnel: &Tunnel) -> ClientBuilder {
    builder
        .unix_socket(tunnel.path())
        .redirect(redirect::Policy::none())
}

async fn open(
    name: &str,
    target: &Target,
    mac: MacLink,
    tail: Tail,
    versions: Versions,
) -> Result<Live> {
    match target {
        Target::Http { url, auth, proxy } => {
            let headers = auth.headers().map_err(|error| anyhow!("{error}"))?;
            // reqwest needs one for the whole process, which is set only once a model provider
            // is; one that is there stays.
            let _ = thingy_proto::https::crypto_provider().install_default();
            let mut builder = reqwest::Client::builder().default_headers(headers);
            let mut route = None;
            let mut tunnel = None;

            if let Some(proxy) = proxy {
                builder = match proxy {
                    Proxy::Environment(key) => {
                        let value = std::env::var(key).map_err(|_| anyhow!("Check {key}"))?;
                        builder.proxy(parse_proxy(&value)?)
                    }
                    Proxy::Saved(value) => builder.proxy(parse_proxy(value.expose_secret())?),
                    Proxy::Rayfish(rayfish) => {
                        let now = rayfish.proxy().await?;
                        route = Some((rayfish.clone(), now.address.clone()));
                        builder.proxy(parse_proxy(now.url().expose_secret())?)
                    }
                    Proxy::Tailscale(tailscale) => {
                        let open = tunnel.insert(tailscale.tunnel(url).await?);
                        through(builder, open)
                    }
                };
            }

            let http = builder.build().context("could not build the HTTP client")?;
            let transport = McpTransport::http(url, http)
                .await
                .context("MCP connect failed")?;
            let mut live = Live::new(name, transport).await?;
            live.rayfish = route;
            live.tunnel = tunnel;
            Ok(live)
        }
        Target::Stdio(stdio) => match stdio.place {
            McpPlace::Mac => open_on_mac(name, stdio, mac).await,
            McpPlace::Server => match server_dir() {
                Some(dir) => open_here(name, stdio, &dir, tail, versions).await,
                None => bail!(
                    "This Thingy server cannot run commands, so it cannot start this server. \
                     Run it on the Mac instead."
                ),
            },
            McpPlace::Unknown => bail!("This server runs in a place this Thingy does not know."),
        },
        Target::Hosted { hosted, owner } => {
            let owner = owner.upgrade().context("The user is gone")?;
            open_hosted(name, hosted, &owner, tail).await
        }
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
async fn open_here(
    name: &str,
    stdio: &Stdio,
    cwd: &Path,
    tail: Tail,
    versions: Versions,
) -> Result<Live> {
    let home = server_shell::command_env()
        .into_iter()
        .find_map(|(name, value)| (name == "HOME").then_some(value));
    let mut command = Command::new(&stdio.command);
    server_shell::prefer_oom_kill_child(&mut command, server_shell::OomScore::Mcp);
    command
        .args(
            runner_args(stdio, cwd, versions)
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
        );
    serve(name, &stdio.command, command, tail).await
}

/// The arguments `stdio` starts with. `npx` and `uvx` keep what they fetched first, so a
/// package with no version pinned is asked for as `versions` says.
fn runner_args(stdio: &Stdio, cwd: &Path, versions: Versions) -> Vec<String> {
    let mut args = stdio.args.clone();

    match stdio.command.as_str() {
        "uvx" if versions == Versions::Newest => args.insert(0, "--refresh".to_owned()),
        "npx" => {
            let package = args
                .iter()
                .position(|arg| !matches!(arg.as_str(), "-y" | "--yes"));

            if let Some(at) = package
                && is_unpinned(&args[at])
                && !is_installed(&args[at], cwd)
            {
                args[at].push_str("@latest");
                args.insert(
                    0,
                    match versions {
                        Versions::Newest => "--prefer-online",
                        Versions::Cached => "--prefer-offline",
                    }
                    .to_owned(),
                );
            }
        }
        _ => {}
    }

    args
}

/// Whether `package` is a registry name with no version, such as `@scope/name`.
fn is_unpinned(package: &str) -> bool {
    let name = match package.strip_prefix('@') {
        Some(scoped) => match scoped.split_once('/') {
            Some((_, name)) => name,
            None => return false,
        },
        None => package,
    };

    !name.is_empty() && !name.starts_with(['-', '.', '~']) && !name.contains(['@', '/', ':', '\\'])
}

/// Whether `package` is installed where `npx` looks before the registry: that copy, perhaps
/// a private one, is the one to run.
fn is_installed(package: &str, cwd: &Path) -> bool {
    [
        cwd.join("node_modules"),
        cwd.join(".npm-global/lib/node_modules"),
    ]
    .iter()
    .any(|modules| modules.join(package).exists() || modules.join(".bin").join(package).exists())
        || cwd.join(".npm-global/bin").join(package).exists()
}

/// Starts a server an agent wrote, with `owner`'s secrets it was allowed.
async fn open_hosted(name: &str, hosted: &Hosted, owner: &User, tail: Tail) -> Result<Live> {
    let hosting = owner
        .hosting
        .as_ref()
        .context("This Thingy server cannot run servers of its own")?;
    let lease = owner.lease_secrets(&hosted.secrets).await?;
    let mut command = hosting.command(&hosted.user).await?;

    if let Some(lease) = &lease {
        command.envs(lease.env().iter().map(|(name, value)| (name, value)));
    }

    let mut live = serve(name, "The server", command, tail).await?;
    live._lease = lease;
    Ok(live)
}

/// Runs `command`, called `program` in errors, and speaks MCP with it. What it
/// writes to its standard error goes to `tail`.
async fn serve(name: &str, program: &str, mut command: Command, tail: Tail) -> Result<Live> {
    let mut child = command
        .kill_on_drop(true)
        .stdin(ProcessStdio::piped())
        .stdout(ProcessStdio::piped())
        .stderr(ProcessStdio::piped())
        .spawn()
        .map_err(|error| anyhow!("{program} could not start: {error}"))?;

    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(keep_tail(stderr, tail.clone()));
    }

    let reader = child.stdout.take().context("Missing MCP stdout")?;
    let writer = child.stdin.take().context("Missing MCP stdin")?;
    let service = match McpTransport::serve((reader, writer)).await {
        Ok(service) => service,
        Err(error) => {
            // The process is gone by now, or going: give its output a moment.
            tokio::time::sleep(Duration::from_millis(200)).await;
            let said = said_last(&tail);

            if said.is_empty() {
                bail!("It did not answer as an MCP server: {error}");
            }

            bail!("It did not answer as an MCP server. It said: {said}");
        }
    };

    let mut live = Live::new(name, service).await?;
    live.child = Some(child);
    live.stderr = Some(tail);
    Ok(live)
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
async fn keep_tail(mut stream: impl AsyncRead + Unpin, tail: Tail) {
    let mut buffer = [0u8; 1024];

    while let Ok(read) = stream.read(&mut buffer).await {
        if read == 0 {
            break;
        }

        let mut kept = tail.lock().unwrap_or_else(PoisonError::into_inner);
        kept.push_str(&String::from_utf8_lossy(&buffer[..read]));

        if kept.len() > LOG_TAIL {
            let mut cut = kept.len() - LOG_TAIL;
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
async fn open_on_mac(name: &str, stdio: &Stdio, mac: MacLink) -> Result<Live> {
    let Some(connection) = mac else {
        match &stdio.computer {
            Some(computer) => bail!(
                "This server runs on {}, which is not linked to Thingy right now. Tell the user \
                 to open Thingy there and try again, or to pick another computer for it.",
                computer.name
            ),
            None => bail!(MAC_NOT_LINKED),
        }
    };
    let (send, recv) = connection
        .open_bi()
        .await
        .map_err(|error| anyhow!("Thingy could not reach the Mac: {error}"))?;
    Live::new(name, start_bridged(send, recv, stdio).await?).await
}

/// Asks the Mac on `send` and `recv` to start `stdio`, then speaks MCP over them.
async fn start_bridged(
    mut send: impl AsyncWrite + Unpin + Send + 'static,
    mut recv: impl AsyncRead + Unpin + Send + 'static,
    stdio: &Stdio,
) -> Result<McpTransport> {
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

    McpTransport::serve((recv, send))
        .await
        .map_err(|error| anyhow!("It did not answer as an MCP server on the Mac: {error}"))
}
