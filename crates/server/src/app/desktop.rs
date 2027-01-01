//! The Macs the users' desktop apps run on, linked over iroh with
//! `thingy_proto::desktop`, and the sessions the assistant runs on them. The
//! app dials in and keeps its connection open; the server opens one stream
//! on it per turn that uses the Mac, which starts with `Begin` and ends with
//! `End`. The Mac opens a stream of its own for each connection a command
//! that uses secrets makes to the secrets proxy ([`MacTunnel`]).

use super::{App, UserNotice};
use crate::{
    agent::planner::screen::Screens,
    agent::shared_chat::user_wrote,
    protocol::desktop::{
        Access, LocalMcpContent, LocalMcpServer, MacStream, Push, Reply, Request, TunnelKey, Work,
        is_local_mcp, read_frame, write_frame,
    },
    routines::waits,
    store::{AppPermissionRow, SignIn},
};
use anyhow::Result;
use flashmind::{
    core::Conversation,
    tools::mcp::{McpBlob, McpContent, McpToolCallResult},
};
use futures::FutureExt;
use iroh::{
    EndpointId,
    endpoint::{Connection, RecvStream, SendStream, VarInt},
};
use std::{
    collections::HashMap,
    io, mem,
    net::SocketAddr,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use thingy_proto::owner::Owner;
use tokio::{
    sync::{Notify, broadcast, watch},
    task::JoinSet,
    time::{Instant, error::Elapsed, timeout, timeout_at},
};

/// How long one local MCP tool call on the desktop may take.
const LOCAL_MCP_CALL_WAIT: Duration = Duration::from_secs(130);
/// wait starts again each time the Mac says it holds the action for the user.
const REPLY_WAIT: Duration = Duration::from_secs(60);
/// How long ending a session may take before the stream is dropped.
const END_WAIT: Duration = Duration::from_secs(5);
/// How long a stream the Mac opens may take to say what it is.
const OPENING_WAIT: Duration = Duration::from_secs(10);
/// How long a Mac that just linked has to say what it allows, before the routines waiting for it
/// run; apps released before it do not say.
const ACCESS_WAIT: Duration = Duration::from_secs(5);
/// The longest goal the Mac shows while the assistant works.
const MAX_GOAL_CHARS: usize = 80;

/// Why the server closed a desktop connection.
const REFUSED: (u32, &[u8]) = (1, b"this key is not linked to an account");
const REMOVED: (u32, &[u8]) = (3, b"access to this server ended");
const REPLACED: (u32, &[u8]) = (2, b"the same app connected again");

/// The Macs connected now, by their endpoint id.
#[derive(Default)]
pub(crate) struct Desktops {
    links: Mutex<HashMap<EndpointId, Link>>,
    /// Orders the links, so the newest of a user's Macs is the one used.
    linked: AtomicU64,
    /// Wakes tasks waiting for a Mac to connect.
    connected: Notify,
    /// The tunnels to the secrets proxy Macs may open now.
    tunnels: Tunnels,
}

/// Live tunnel keys: the user whose Mac may use each, and where the proxy
/// listens.
type Tunnels = Arc<Mutex<HashMap<TunnelKey, Tunnel>>>;

struct Tunnel {
    user: String,
    proxy: SocketAddr,
}

/// Lets `user`'s Mac open tunnels to the secrets proxy until it is dropped:
/// as long as one command there runs with secrets.
pub(crate) struct MacTunnel {
    key: TunnelKey,
    tunnels: Tunnels,
}

impl MacTunnel {
    pub(crate) fn key(&self) -> &TunnelKey {
        &self.key
    }
}

impl Drop for MacTunnel {
    fn drop(&mut self) {
        self.tunnels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.key);
    }
}

struct Link {
    user: String,
    connection: Connection,
    order: u64,
    /// What the Mac pushes of its screen in live mode.
    screens: Arc<Screens>,
    /// What the user lets the assistant do on it, as it last pushed.
    access: watch::Sender<MacAccess>,
    /// Local MCP servers saved on this computer, as it last pushed.
    local_mcp: watch::Sender<Vec<LocalMcpServer>>,
    /// Its name as the user sees it, from when its key was linked.
    name: Option<String>,
}

/// What a linked Mac said it allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MacAccess {
    /// It just linked and may still say.
    Awaited,
    /// It had its time to say and did not, as apps released before it do.
    Unsaid,
    Said(Access),
}

impl MacAccess {
    /// What it allows: everything until it says otherwise.
    fn allowed(self) -> Access {
        match self {
            Self::Awaited | Self::Unsaid => Access::ALL,
            Self::Said(access) => access,
        }
    }
}

/// A user's linked Mac, and what they let the assistant do on it.
pub(crate) struct LinkedMac {
    pub(crate) connection: Connection,
    pub(crate) access: Access,
    /// Its name as the user sees it, such as "Sam's MacBook Air".
    pub(crate) name: Option<String>,
}

impl Desktops {
    /// Adds `connection` for `user`, replacing and closing an older one
    /// from the same key. Returns where its pushes go. Until the Mac pushes
    /// its access, it allows everything, as apps released before it do.
    pub(crate) fn add(&self, user: &str, connection: Connection, name: Option<String>) -> Pushed {
        let pushed = Pushed {
            screens: Arc::new(Screens::default()),
            access: watch::Sender::new(MacAccess::Awaited),
            local_mcp: watch::Sender::new(Vec::new()),
        };
        let link = Link {
            user: user.to_owned(),
            order: self.linked.fetch_add(1, Ordering::Relaxed),
            connection: connection.clone(),
            screens: pushed.screens.clone(),
            access: pushed.access.clone(),
            local_mcp: pushed.local_mcp.clone(),
            name,
        };
        let old = self.lock().insert(connection.remote_id(), link);
        self.connected.notify_waiters();

        if let Some(old) = old
            && old.connection.stable_id() != connection.stable_id()
        {
            old.connection
                .close(VarInt::from_u32(REPLACED.0), REPLACED.1);
        }

        pushed
    }

    /// Removes `connection`, unless a newer one from its key replaced it.
    pub(crate) fn remove(&self, connection: &Connection) {
        let mut links = self.lock();
        let id = connection.remote_id();

        if links
            .get(&id)
            .is_some_and(|link| link.connection.stable_id() == connection.stable_id())
        {
            links.remove(&id);
        }
    }

    /// Closes the links of `user`'s Macs, once they lost access.
    pub(crate) fn close_user(&self, user: &str) {
        self.lock().retain(|_, link| {
            if link.user != user {
                return true;
            }

            link.connection
                .close(VarInt::from_u32(REMOVED.0), REMOVED.1);
            false
        });
    }

    /// A tunnel `user`'s Macs may open to the proxy at `proxy`.
    pub(crate) fn open_tunnel(&self, user: &str, proxy: SocketAddr) -> MacTunnel {
        let key = TunnelKey::generate();
        let tunnel = Tunnel {
            user: user.to_owned(),
            proxy,
        };

        self.tunnels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.clone(), tunnel);
        MacTunnel {
            key,
            tunnels: self.tunnels.clone(),
        }
    }

    /// Where `key` leads, when it is live and belongs to `user`.
    fn tunnel_of(&self, user: &str, key: &TunnelKey) -> Option<SocketAddr> {
        self.tunnels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key)
            .filter(|tunnel| tunnel.user == user)
            .map(|tunnel| tunnel.proxy)
    }

    /// `user`'s Mac that linked last and is still open.
    pub(crate) fn of_user(&self, user: &str) -> Option<LinkedMac> {
        self.newest(user, |link| LinkedMac {
            connection: link.connection.clone(),
            access: link.access.borrow().allowed(),
            name: link.name.clone(),
        })
    }

    /// Resolves the next time a Mac connects.
    pub(crate) fn connected(&self) -> tokio::sync::futures::Notified<'_> {
        self.connected.notified()
    }

    /// The link to `user`'s computer `id`, while it is open; without an id, to
    /// the Mac that linked last.
    pub(crate) fn link_of(&self, user: &str, id: Option<&EndpointId>) -> Option<Connection> {
        let Some(id) = id else {
            return self.of_user(user).map(|mac| mac.connection);
        };

        self.lock()
            .get(id)
            .filter(|link| link.user == user && link.connection.close_reason().is_none())
            .map(|link| link.connection.clone())
    }

    /// What that Mac pushes of its screen.
    pub(crate) fn screens_of(&self, user: &str) -> Option<Arc<Screens>> {
        self.newest(user, |link| link.screens.clone())
    }

    /// Local MCP servers advertised by `user`'s linked computers, newest
    /// linked computer winning when two advertise the same server id.
    pub(crate) fn local_mcp_of(&self, user: &str) -> Vec<(Connection, LocalMcpServer)> {
        let mut links: Vec<(u64, Connection, Vec<LocalMcpServer>)> = self
            .lock()
            .values()
            .filter(|link| link.user == user && link.connection.close_reason().is_none())
            .map(|link| {
                (
                    link.order,
                    link.connection.clone(),
                    link.local_mcp.borrow().clone(),
                )
            })
            .collect();
        links.sort_by_key(|a| std::cmp::Reverse(a.0));

        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for (_, connection, servers) in links {
            for server in servers {
                if is_local_mcp(&server.id) && seen.insert(server.id.clone()) {
                    out.push((connection.clone(), server));
                }
            }
        }
        out
    }

    /// Permission rows for `user`'s linked local MCP servers.
    pub(crate) fn local_mcp_rules_of(&self, user: &str) -> Vec<AppPermissionRow> {
        self.local_mcp_of(user)
            .into_iter()
            .map(|(_, server)| AppPermissionRow {
                app: server.id,
                level: server.level,
                allowed: server.allowed,
            })
            .collect()
    }

    /// Calls `tool` on `user`'s linked local MCP server `server_id`.
    pub(crate) async fn call_local_mcp(
        &self,
        user: &str,
        server_id: &str,
        tool: &str,
        arguments: &serde_json::Value,
    ) -> std::result::Result<McpToolCallResult, String> {
        let connection = self
            .local_mcp_of(user)
            .into_iter()
            .find(|(_, server)| server.id == server_id)
            .map(|(connection, _)| connection)
            .ok_or_else(|| {
                "This local MCP server runs on your computer, which is not connected right now. \
                 Open Thingy on that computer and try again."
                    .to_owned()
            })?;
        let arguments_json = serde_json::to_string(arguments)
            .map_err(|error| format!("Invalid tool arguments: {error}"))?;
        let (mut send, mut recv) = connection
            .open_bi()
            .await
            .map_err(|error| format!("Thingy could not reach your computer: {error}"))?;
        let request = Request::McpCall {
            server: server_id.to_owned(),
            tool: tool.to_owned(),
            arguments_json,
        };
        write_frame(&mut send, &request)
            .await
            .map_err(|error| format!("Thingy could not reach your computer: {error}"))?;
        let _ = send.finish();

        let reply = timeout(LOCAL_MCP_CALL_WAIT, read_frame::<Reply>(&mut recv))
            .await
            .map_err(|_| "The local MCP server did not answer in time.".to_owned())?
            .map_err(|error| format!("Connection to your computer dropped: {error}"))?;

        match reply {
            Some(Reply::McpResult { content, is_error }) => {
                let content = content
                    .into_iter()
                    .map(|item| match item {
                        LocalMcpContent::Text(text) => McpContent::Text(text),
                        LocalMcpContent::Blob {
                            uri,
                            mime_type,
                            data,
                        } => McpContent::Blob(McpBlob {
                            uri,
                            mime_type,
                            data,
                        }),
                    })
                    .collect();
                Ok(McpToolCallResult { content, is_error })
            }
            Some(Reply::Failed { reason, .. }) => Err(reason),
            Some(other) => Err(format!("Unexpected reply from computer: {other:?}")),
            None => Err("Your computer closed the stream before answering.".to_owned()),
        }
    }

    /// Marks `tool_slug` as always allowed on `user`'s linked local MCP server
    /// `server_id`, both in memory now and persisted on that computer.
    pub(crate) async fn allow_local_mcp_tool(
        &self,
        user: &str,
        server_id: &str,
        tool_slug: &str,
    ) -> Result<()> {
        let normalized = tool_slug.trim().to_ascii_uppercase();
        let target = {
            let links = self.lock();
            links
                .values()
                .filter(|link| link.user == user && link.connection.close_reason().is_none())
                .max_by_key(|link| {
                    let has_server = link
                        .local_mcp
                        .borrow()
                        .iter()
                        .any(|item| item.id == server_id);
                    (has_server, link.order)
                })
                .and_then(|link| {
                    let has_server = link
                        .local_mcp
                        .borrow()
                        .iter()
                        .any(|item| item.id == server_id);
                    has_server.then(|| (link.connection.clone(), link.local_mcp.clone()))
                })
        };
        let Some((connection, sender)) = target else {
            return Ok(());
        };

        sender.send_if_modified(|servers| {
            let Some(server) = servers.iter_mut().find(|item| item.id == server_id) else {
                return false;
            };
            if server.allowed.contains(&normalized) {
                return false;
            }
            server.allowed.push(normalized.clone());
            server.allowed.sort();
            true
        });

        let (mut send, mut recv) = connection.open_bi().await?;
        let request = Request::AllowLocalMcpTool {
            server: server_id.to_owned(),
            tool: normalized,
        };
        write_frame(&mut send, &request).await?;
        let _ = send.finish();
        let _ = timeout(REPLY_WAIT, read_frame::<Reply>(&mut recv)).await;
        Ok(())
    }

    fn newest<T>(&self, user: &str, take: impl Fn(&Link) -> T) -> Option<T> {
        self.lock()
            .values()
            .filter(|link| link.user == user && link.connection.close_reason().is_none())
            .max_by_key(|link| link.order)
            .map(take)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<EndpointId, Link>> {
        self.links.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl App {
    /// Keeps the Mac on `connection` linked until the connection closes. A key
    /// that is not linked to an account, or not the owner's on a single-user
    /// server, is refused; this never makes an account.
    pub(crate) async fn link_desktop(self: &Arc<Self>, connection: Connection) -> Result<()> {
        let endpoint = connection.remote_id();
        let Some(user) = self.desktop_user(&endpoint).await? else {
            log::info!("desktop link refused; key={endpoint}");
            connection.close(VarInt::from_u32(REFUSED.0), REFUSED.1);
            return Ok(());
        };

        log::info!("desktop linked; user={user} key={endpoint}");
        let name = match self.store.key_name(&endpoint).await {
            Ok(name) => name.filter(|name| !name.trim().is_empty()),
            Err(e) => {
                log::warn!("reading the linked Mac's name: {e:#}");
                None
            }
        };
        let pushed = self.desktops.add(&user, connection.clone(), name);
        // Followed from before the first push.
        let told = pushed.access.subscribe();
        let access = pushed.access.clone();
        let taking = async {
            tokio::join!(
                take_pushes(&connection, pushed, &user, &self.notifications),
                take_tunnels(&connection, &user, &self.desktops),
                self.resume_routines(&user, access, told),
            );
        };
        let closed = tokio::select! {
            closed = connection.closed() => closed,
            () = taking => connection.closed().await,
        };
        self.desktops.remove(&connection);
        let _ = self.notifications.send(UserNotice::changed(&user, ""));
        log::info!("desktop unlinked; user={user} key={endpoint}: {closed}");
        Ok(())
    }

    /// Starts the routines that waited for `user`'s Mac: once it said what it allows, and again
    /// each time that changes. Never returns; the link's end drops it.
    async fn resume_routines(
        self: &Arc<Self>,
        user: &str,
        pushed: watch::Sender<MacAccess>,
        mut told: watch::Receiver<MacAccess>,
    ) {
        if timeout(ACCESS_WAIT, told.changed()).await.is_err() {
            pushed.send_if_modified(|access| {
                let silent = *access == MacAccess::Awaited;

                if silent {
                    log::debug!("the Mac did not say what it allows; user={user}");
                    *access = MacAccess::Unsaid;
                }

                silent
            });
            told.mark_unchanged();
        }

        loop {
            if let Some(user) = self.user(user) {
                waits::resume_on_mac(self, &user).await;
            }

            if told.changed().await.is_err() {
                return;
            }
        }
    }

    /// The account `endpoint` is linked to, when it may use the server.
    async fn desktop_user(&self, endpoint: &EndpointId) -> Result<Option<String>> {
        let Some(SignIn::Account { account, .. }) = self.store.linked_sign_in(endpoint).await?
        else {
            return Ok(None);
        };

        // A server nobody claimed yet links no computer.
        if self.instance_owner().await?.is_none() || !self.may_sign_in(&account.id).await? {
            return Ok(None);
        }

        Ok(Some(account.id))
    }

    /// A tunnel `user`'s Mac may open to the secrets proxy at `proxy`, while
    /// the returned guard lives.
    pub(crate) fn open_mac_tunnel(&self, user: &str, proxy: SocketAddr) -> MacTunnel {
        self.desktops.open_tunnel(user, proxy)
    }

    /// `user`'s Mac and what they let the assistant do on it, when one is
    /// linked now.
    pub(crate) fn mac_of(&self, user: &str) -> Option<LinkedMac> {
        self.desktops.of_user(user)
    }

    /// Waits until `until` for one of `user`'s linked Macs to connect, when
    /// their account has a computer key and none is connected yet.
    pub(crate) async fn wait_for_linked_mac(&self, user: &str, until: Instant) {
        if Instant::now() >= until || self.mac_of(user).is_some() {
            return;
        }

        let has_desktop = match self.store.live_keys(user).await {
            Ok(keys) => keys
                .iter()
                .any(|key| key.kind == crate::protocol::DeviceKind::Desktop {}),
            Err(error) => {
                log::warn!("unable to check linked computers: {error:#}; user={user}");
                false
            }
        };

        if !has_desktop {
            return;
        }

        log::info!("waiting for linked Mac before resuming turn; user={user}");
        let mut runs = self.runs.subscribe();

        loop {
            let connected = self.desktops.connected();
            tokio::pin!(connected);
            // Register in `Notify`'s wait list before checking `mac_of`, so a
            // link added between the check and `.await` wakes this task.
            connected.as_mut().enable();

            if self.mac_of(user).is_some() || self.draining() {
                return;
            }

            tokio::select! {
                waited = timeout_at(until, &mut connected) => {
                    if waited.is_err() {
                        log::info!("linked Mac reconnect grace elapsed; user={user}");
                        return;
                    }
                }
                _ = runs.wait_for(|_| self.draining()) => return,
            }
        }
    }

    /// Whether `user` lets the assistant run commands on their Mac.
    pub(crate) fn runs_commands_of(&self, user: &str) -> bool {
        self.mac_of(user).is_some_and(|mac| mac.access.commands)
    }

    /// Whether routines that waited for `user`'s Mac may start on it: not before it said what it
    /// allows, as until then it seems to allow everything.
    pub(crate) fn runs_routines_of(&self, user: &str) -> bool {
        self.desktops
            .newest(user, |link| {
                let access = *link.access.borrow();
                access != MacAccess::Awaited && access.allowed().commands
            })
            .unwrap_or(false)
    }

    /// `user`'s Mac when they let the assistant see and use its screen.
    pub(crate) fn screen_of(&self, user: &str) -> Option<Connection> {
        self.mac_of(user)
            .filter(|mac| mac.access.screen)
            .map(|mac| mac.connection)
    }

    /// What `user`'s Mac pushes of its screen, when one is linked now.
    pub(crate) fn screens_of(&self, user: &str) -> Option<Arc<Screens>> {
        self.desktops.screens_of(user)
    }
}

/// Where a link's pushes go.
#[derive(Clone)]
pub(crate) struct Pushed {
    screens: Arc<Screens>,
    access: watch::Sender<MacAccess>,
    local_mcp: watch::Sender<Vec<LocalMcpServer>>,
}

/// Takes each stream the Mac opens to push to, until the connection closes.
/// Streams are read side by side, so a short one, such as the access, is
/// not held up behind the screen's, which stays open while live mode is on.
async fn take_pushes(
    connection: &Connection,
    pushed: Pushed,
    user: &str,
    notifications: &broadcast::Sender<UserNotice>,
) {
    let mut streams = JoinSet::new();

    loop {
        tokio::select! {
            accepted = connection.accept_uni() => {
                let Ok(recv) = accepted else { break };
                streams.spawn(take_stream(
                    recv,
                    pushed.clone(),
                    user.to_owned(),
                    notifications.clone(),
                ));
            }
            Some(done) = streams.join_next() => {
                if let Err(e) = done {
                    log::warn!("reading a push from the Mac panicked: {e}");
                }
            }
        }
    }
}

/// Takes each stream the Mac opens both ways, until the connection closes:
/// tunnels to the secrets proxy for a command of `user`'s running there.
async fn take_tunnels(connection: &Connection, user: &str, desktops: &Desktops) {
    let mut streams = JoinSet::new();

    loop {
        tokio::select! {
            accepted = connection.accept_bi() => {
                let Ok((send, mut recv)) = accepted else { break };
                let opened = timeout(OPENING_WAIT, read_frame::<MacStream>(&mut recv)).await;

                let proxy = match opened {
                    Ok(Ok(Some(MacStream::Tunnel { key }))) => desktops.tunnel_of(user, &key),
                    Ok(Ok(Some(other))) => {
                        log::debug!("an unknown stream from the Mac: {other:?}");
                        None
                    }
                    Ok(Ok(None)) => None,
                    Ok(Err(e)) => {
                        log::debug!("a stream from the Mac broke: {e}");
                        None
                    }
                    Err(_) => {
                        log::debug!("a stream from the Mac did not say what it is in time");
                        None
                    }
                };

                let Some(proxy) = proxy else {
                    log::info!("refused a tunnel from the Mac: its key is not live");
                    continue;
                };

                streams.spawn(tunnel(send, recv, proxy));
            }
            Some(done) = streams.join_next() => {
                if let Err(e) = done {
                    log::warn!("a tunnel from the Mac panicked: {e}");
                }
            }
        }
    }
}

/// Carries one of a Mac command's connections to the secrets proxy at `proxy`.
async fn tunnel(send: SendStream, recv: RecvStream, proxy: SocketAddr) {
    let carried = async {
        let mut server = tokio::net::TcpStream::connect(proxy).await?;
        let mut mac = tokio::io::join(recv, send);
        tokio::io::copy_bidirectional(&mut mac, &mut server).await
    };

    if let Err(e) = carried.await {
        log::debug!("a tunnel from the Mac ended: {e}");
    }
}

/// Reads one pushed stream. Of the screen the newest update is kept; a
/// screen stream that ends leaves none, as live mode ended.
async fn take_stream(
    mut recv: RecvStream,
    pushed: Pushed,
    user: String,
    notifications: broadcast::Sender<UserNotice>,
) {
    let Pushed {
        screens,
        access,
        local_mcp,
    } = pushed;
    let mut updates = 0u64;

    loop {
        match read_frame::<Push>(&mut recv).await {
            Ok(Some(Push::Screen(update))) => {
                updates += 1;
                screens.push(update);
            }
            Ok(Some(Push::Access(now))) => {
                log::info!(
                    "the Mac allows commands: {}, screen: {}",
                    now.commands,
                    now.screen
                );
                access.send_replace(MacAccess::Said(now));
            }
            Ok(Some(Push::LocalMcp(servers))) => {
                let valid: Vec<LocalMcpServer> = servers
                    .into_iter()
                    .filter(|server| is_local_mcp(&server.id))
                    .collect();
                log::info!("desktop pushed local MCP servers; count={}", valid.len());
                local_mcp.send_replace(valid);
                let _ = notifications.send(UserNotice::changed(&user, ""));
            }
            Ok(Some(other)) => log::debug!("an unknown push from the Mac: {other:?}"),
            Ok(None) => break,
            Err(e) => {
                log::debug!("a push stream from the Mac broke: {e}");
                break;
            }
        }
    }

    if updates > 0 {
        log::info!("the Mac stopped pushing its screen after {updates} updates");
        screens.clear();
    }
}

/// Why a request on the Mac got no answer.
#[derive(Debug, thiserror::Error)]
pub(crate) enum MacError {
    /// The person pressed Stop; the turn does not use the Mac again.
    #[error("the user pressed Stop on their Mac")]
    Stopped,
    #[error("{0}")]
    Lost(String),
}

/// One turn's use of a Mac: a session opened on the first request and ended
/// when the turn ends, by `end` or, on any other way out, by dropping it.
pub(crate) struct MacSession {
    connection: Connection,
    goal: String,
    state: Owner<State>,
    /// Set once the user allowed this turn to act on the Mac.
    allowed: AtomicBool,
    /// What the Mac pushes of its screen, when it is linked with them.
    screens: Option<Arc<Screens>>,
    /// Counts the times the Mac said it holds an action for the user.
    holdings: watch::Sender<u64>,
    reply_wait: Duration,
    /// How the planner wants the task done on the Mac; `None` leaves it to
    /// the user's setting there.
    work: std::sync::Mutex<Option<Work>>,
    /// Whether the user lets the assistant run commands on the Mac.
    commands: bool,
}

#[derive(Default)]
enum State {
    #[default]
    Closed,
    Open(Stream),
    /// The person pressed Stop: no session opens again this turn.
    Stopped,
}

impl MacSession {
    pub(crate) fn new(connection: Connection, goal: String) -> Self {
        Self {
            connection,
            goal,
            state: Owner::new(),
            allowed: AtomicBool::new(false),
            screens: None,
            holdings: watch::Sender::new(0),
            reply_wait: REPLY_WAIT,
            work: std::sync::Mutex::new(None),
            commands: true,
        }
    }

    /// The session, running commands only when `commands`.
    pub(crate) fn with_commands(mut self, commands: bool) -> Self {
        self.commands = commands;
        self
    }

    /// Whether the user lets the assistant run commands on the Mac.
    pub(crate) fn runs_commands(&self) -> bool {
        self.commands
    }

    /// The planner chose how the task works on the Mac: in front or in the
    /// background. A session open already hears it at once, through
    /// `Begin` again; one not open yet begins with it.
    pub(crate) async fn set_work(&self, work: Work) -> Result<(), MacError> {
        let was = self
            .work
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(work);
        let open = self
            .state
            .run(|state| async { matches!(state, State::Open(_)) }.boxed())
            .await;

        if was == Some(work) || !open {
            return Ok(());
        }

        match self.ask(&self.begin_request()).await? {
            Reply::Failed { reason, .. } => Err(MacError::Lost(reason)),
            _ => Ok(()),
        }
    }

    /// A turn of a longer talk is over: the session ends, so the next
    /// turn's first request begins a new one, the Mac picking its target
    /// app afresh, and the planner's choice of where to work goes with it.
    pub(crate) async fn end_turn(&self) {
        *self
            .work
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.end().await;
    }

    fn begin_request(&self) -> Request {
        Request::Begin {
            goal: self.goal.clone(),
            holds: true,
            work: *self
                .work
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        }
    }

    /// Follows how many times the Mac said it holds an action for the user,
    /// such as while they took over the mouse.
    pub(crate) fn holdings(&self) -> watch::Receiver<u64> {
        self.holdings.subscribe()
    }

    /// The session, reading the screen from what the Mac pushes.
    pub(crate) fn with_screens(mut self, screens: Option<Arc<Screens>>) -> Self {
        self.screens = screens;
        self
    }

    /// What the Mac pushes of its screen, while it pushes.
    pub(crate) fn screens(&self) -> Option<&Screens> {
        self.screens.as_deref()
    }

    /// What the assistant is doing, as the Mac shows it.
    pub(crate) fn goal(&self) -> &str {
        &self.goal
    }

    pub(crate) fn allowed(&self) -> bool {
        self.allowed.load(Ordering::SeqCst)
    }

    /// Lets the rest of the turn act on the Mac.
    pub(crate) fn allow(&self) {
        self.allowed.store(true, Ordering::SeqCst);
    }

    /// Sends `request` and waits for its reply, opening the session first
    /// when none is open. A `Stopped` reply becomes `MacError::Stopped`.
    pub(crate) async fn ask(&self, request: &Request) -> Result<Reply, MacError> {
        let line = Line {
            connection: self.connection.clone(),
            begin: self.begin_request(),
            screens: self.screens.clone(),
            holdings: self.holdings.clone(),
            reply_wait: self.reply_wait,
        };
        let request = request.clone();
        self.state
            .run(move |state| async move { line.ask(state, &request).await }.boxed())
            .await
    }

    /// Ends the open session, if any, and waits for the Mac to take it.
    pub(crate) async fn end(&self) {
        self.state
            .run(|state| {
                async {
                    if let State::Open(mut stream) = mem::take(state)
                        && let Some((send, recv)) = stream.io.take()
                    {
                        end(send, recv, stream.in_flight).await;
                    }
                }
                .boxed()
            })
            .await
    }
}

/// What one request on the Mac needs, whether or not a session is open.
struct Line {
    connection: Connection,
    begin: Request,
    screens: Option<Arc<Screens>>,
    holdings: watch::Sender<u64>,
    reply_wait: Duration,
}

impl Line {
    async fn ask(&self, state: &mut State, request: &Request) -> Result<Reply, MacError> {
        // Taken out while it runs: a request cut off midway leaves the state
        // closed, and the dropped stream ends the session.
        let mut stream = match mem::take(state) {
            State::Stopped => {
                *state = State::Stopped;
                return Err(MacError::Stopped);
            }
            State::Open(stream) => stream,
            State::Closed => match self.begin().await {
                Ok(stream) => stream,
                Err(MacError::Stopped) => {
                    *state = State::Stopped;
                    return Err(MacError::Stopped);
                }
                Err(e) => return Err(e),
            },
        };

        match self.reply(&mut stream, request).await {
            Ok(Ok(Reply::Stopped {})) => {
                stream.forget();
                *state = State::Stopped;
                Err(MacError::Stopped)
            }
            Ok(Ok(reply)) => {
                *state = State::Open(stream);
                Ok(reply)
            }
            Ok(Err(e)) => Err(MacError::Lost(format!(
                "the connection to the Mac broke: {e}"
            ))),
            Err(_) => Err(MacError::Lost("the Mac did not answer in time".to_owned())),
        }
    }

    /// Sends `request` on `stream` and waits for its reply: up to
    /// `REPLY_WAIT`, and on for as long as the Mac says it holds the action
    /// for the user, such as while they took over the mouse. It says so with
    /// `Holding` frames, or in live mode with the screens it pushes.
    async fn reply(
        &self,
        stream: &mut Stream,
        request: &Request,
    ) -> std::result::Result<io::Result<Reply>, Elapsed> {
        match timeout(self.reply_wait, stream.send(request)).await? {
            Ok(()) => {}
            Err(e) => return Ok(Err(e)),
        }

        loop {
            let reply = {
                let receive = stream.receive();
                tokio::pin!(receive);

                loop {
                    match timeout(self.reply_wait, &mut receive).await {
                        Ok(reply) => break reply,
                        Err(elapsed) if !self.held() => return Err(elapsed),
                        Err(_) => log::info!("the Mac holds the action for the user; waiting on"),
                    }
                }
            };

            match reply {
                Ok(Reply::Holding { held }) => {
                    log::info!("the Mac holds the action for the user ({held}); waiting on");
                    self.holdings.send_modify(|count| *count += 1);
                }
                reply => return Ok(reply),
            }
        }
    }

    /// Whether the Mac's newest screen says it holds the next action.
    fn held(&self) -> bool {
        self.screens
            .as_ref()
            .and_then(|screens| screens.newest())
            .is_some_and(|seen| seen.update.held.is_some())
    }

    async fn begin(&self) -> Result<Stream, MacError> {
        let lost =
            |e: &dyn std::fmt::Display| MacError::Lost(format!("could not reach the Mac: {e}"));
        let (send, recv) = match timeout(REPLY_WAIT, self.connection.open_bi()).await {
            Ok(Ok(io)) => io,
            Ok(Err(e)) => return Err(lost(&e)),
            Err(_) => return Err(lost(&"it did not answer in time")),
        };
        let mut stream = Stream {
            io: Some((send, recv)),
            in_flight: false,
        };

        match timeout(self.reply_wait, stream.exchange(&self.begin)).await {
            Ok(Ok(Reply::Stopped {})) => {
                stream.forget();
                Err(MacError::Stopped)
            }
            Ok(Ok(Reply::Failed { reason, .. })) => Err(MacError::Lost(reason)),
            Ok(Ok(_)) => Ok(stream),
            Ok(Err(e)) => Err(lost(&e)),
            Err(_) => Err(lost(&"it did not answer in time")),
        }
    }
}

/// An open session's stream. Dropped while open, it ends the session in the background.
struct Stream {
    io: Option<(SendStream, RecvStream)>,
    /// A request went out and its reply has not been read.
    in_flight: bool,
}

impl Stream {
    async fn exchange(&mut self, request: &Request) -> io::Result<Reply> {
        self.send(request).await?;
        self.receive().await
    }

    async fn send(&mut self, request: &Request) -> io::Result<()> {
        self.in_flight = true;
        let (send, _) = self.io()?;
        write_frame(send, request).await
    }

    /// Reads the next frame: the reply, or a `Holding` before it.
    async fn receive(&mut self) -> io::Result<Reply> {
        let (_, recv) = self.io()?;
        let reply = read_frame(recv).await?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::UnexpectedEof, "the Mac ended the session")
        })?;

        if !matches!(reply, Reply::Holding { .. }) {
            self.in_flight = false;
        }

        Ok(reply)
    }

    fn io(&mut self) -> io::Result<&mut (SendStream, RecvStream)> {
        self.io
            .as_mut()
            .ok_or_else(|| io::Error::other("the session is over"))
    }

    /// Drops the stream without ending it, once the Mac ended it itself.
    fn forget(&mut self) {
        self.io = None;
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let Some((send, recv)) = self.io.take() else {
            return;
        };
        let in_flight = self.in_flight;

        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(end(send, recv, in_flight));
        }
    }
}

/// Sends `End`, reads the reply still owed and its own, and closes the
/// stream. `End` goes out at once, so an action the Mac holds for the user
/// is dropped rather than run once they go on; an app released before that
/// reads it after the reply.
async fn end(mut send: SendStream, mut recv: RecvStream, in_flight: bool) {
    let ending = async {
        write_frame(&mut send, &Request::End {}).await?;

        if in_flight {
            while let Some(Reply::Holding { .. }) = read_frame::<Reply>(&mut recv).await? {}
        }

        read_frame::<Reply>(&mut recv).await?;
        send.finish().map_err(io::Error::other)
    };

    match timeout(END_WAIT, ending).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => log::debug!("ending a Mac session failed: {e}"),
        Err(_) => log::debug!("ending a Mac session timed out"),
    }
}

/// Sends `request` on a stream of its own, outside any session, so the Mac
/// shows no overlay, and waits up to `wait` for the one reply. A Mac whose
/// app is too old to read `request` drops the stream, which reads as `Lost`.
pub(crate) async fn ask_once(
    connection: &Connection,
    request: &Request,
    wait: Duration,
) -> Result<Reply, MacError> {
    let lost = |e: &dyn std::fmt::Display| MacError::Lost(format!("could not reach the Mac: {e}"));
    let (mut send, mut recv) = match timeout(REPLY_WAIT, connection.open_bi()).await {
        Ok(Ok(io)) => io,
        Ok(Err(e)) => return Err(lost(&e)),
        Err(_) => return Err(lost(&"it did not answer in time")),
    };
    let exchange = async {
        write_frame(&mut send, request).await?;
        read_frame::<Reply>(&mut recv)
            .await?
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "the Mac ended the stream"))
    };
    let reply = match timeout(wait, exchange).await {
        Ok(Ok(reply)) => reply,
        Ok(Err(e)) => return Err(lost(&e)),
        Err(_) => return Err(MacError::Lost("the Mac did not answer in time".to_owned())),
    };

    if let Err(e) = send.finish() {
        log::debug!("finishing a one-off Mac request: {e}");
    }

    match reply {
        Reply::Stopped {} => Err(MacError::Stopped),
        reply => Ok(reply),
    }
}

/// What a turn works on, as the Mac shows it: the user's last message, on one
/// line and cut short.
pub(crate) fn goal(message: &str, conversation: &Conversation) -> String {
    let text = if message.trim().is_empty() {
        conversation
            .entries()
            .iter()
            .rev()
            .find(|entry| user_wrote(entry))
            .map(|entry| entry.content().to_owned())
            .unwrap_or_default()
    } else {
        message.to_owned()
    };
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");

    if line.chars().count() <= MAX_GOAL_CHARS {
        return line;
    }

    let cut: String = line.chars().take(MAX_GOAL_CHARS - 3).collect();
    format!("{}...", cut.trim_end())
}

#[cfg(test)]
#[path = "../tests/app_desktop.rs"]
mod tests;
