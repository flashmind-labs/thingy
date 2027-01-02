//! One session per stream the server opens: a request, then its reply, in
//! turn until the server finishes the stream. `Begin` shows the overlay and
//! `End` hides it, as does the stream ending or failing. Stop in the overlay
//! ends the session: its next request is answered `Stopped`. `ConnectApp`
//! needs no `Begin`: it runs the Apps page's sign-in and shows no overlay.
//! Nor do the Homebrew requests. A key that closes more than the front tab
//! (`KeyPress::closes_more`) is refused unless the session's goal, the
//! user's own words, asks for that much. While the user has taken over the
//! mouse or keyboard (`pause`), each action waits until they say to go on,
//! for as long as they need: when `Begin` said the server `holds`, the app
//! says it still waits with `Reply::Holding` every `HOLDING_EVERY`, so the
//! server waits on. A request or the end of the stream while it waits drops
//! the action: the server moved on without it.

use super::{
    background,
    hands::{self, Handled, Hands, Spot},
    local_mcp::LocalMcp,
};
use iroh::endpoint::Connection;
use std::{
    future::{Future, pending},
    io,
    pin::Pin,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use thingy_proto::desktop::{
    Access, HOLDING_EVERY, Held, LocalMcpContent, Permission, Reply, Request, read_frame,
    write_frame,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::{mpsc, watch},
    task::{JoinSet, spawn_blocking},
    time::timeout,
};

/// A session, numbered from the app's start.
pub type SessionId = u64;

/// What the person sees while the assistant works.
pub trait Overlay: Send + Sync + 'static {
    /// Session `id` started on `goal`.
    fn begin(&self, id: SessionId, goal: &str);
    /// The assistant clicked or scrolled at `at`.
    fn point(&self, at: Spot);
    /// Session `id` is over. Ending one that never began does nothing.
    fn end(&self, id: SessionId);
    /// A request needed `permission`, which is not granted.
    fn missing(&self, permission: Permission);
    /// The person pressed Stop: every session's overlay goes at once.
    fn stopped(&self);
    /// The next action is held for the person, or no longer.
    fn held(&self, held: Option<Held>);
    /// Where the assistant works now: in front, or in the background in
    /// an app, named when known.
    fn working(&self, place: Place);
}

/// Where the assistant works, for the overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Front,
    Background { app: Option<String> },
}

impl Place {
    /// Where the task working now works.
    fn now() -> Self {
        match background::working() {
            Some(working) if working.mode.background() => Self::Background { app: working.app },
            _ => Self::Front,
        }
    }
}

/// Signs in to app `slug` through this computer, as the Apps page does, for
/// `Request::ConnectApp`; `add` signs in another account. It finishes once
/// the app is connected, or with why it is not.
pub type Connector = Box<
    dyn Fn(String, bool) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> + Send + Sync,
>;

/// The app's side of the desktop link: the overlay, Stop, and the hands
/// each session gets.
pub struct Desktop {
    overlay: Arc<dyn Overlay>,
    hands: Box<dyn Fn() -> Box<dyn Hands> + Send + Sync>,
    connector: Connector,
    /// How many times Stop was pressed. A session started before the
    /// latest press is over.
    stops: watch::Sender<u64>,
    sessions: AtomicU64,
    /// Whether `ask_access` asked already in this launch.
    asked: AtomicBool,
    /// Why the next action waits for the person, while it does.
    held: watch::Sender<Option<Held>>,
    /// How often a held action says it still waits: `HOLDING_EVERY`.
    holding_every: Duration,
    /// What the user lets the assistant do here. A request outside it is
    /// refused, whatever the server offered its model.
    access: watch::Sender<Access>,
    /// Local MCP servers saved on this computer.
    local_mcp: LocalMcp,
}

impl Desktop {
    /// This computer's desktop, shown through `overlay`, signing in to apps
    /// with `connector`.
    pub fn new(overlay: Arc<dyn Overlay>, connector: Connector) -> Arc<Self> {
        Self::with_hands(overlay, connector, hands::new)
    }

    /// This computer's desktop with `local_mcp` serving local MCP tool calls.
    pub fn with_local_mcp(
        overlay: Arc<dyn Overlay>,
        connector: Connector,
        local_mcp: LocalMcp,
    ) -> Arc<Self> {
        Self::build(overlay, connector, hands::new, HOLDING_EVERY, local_mcp)
    }

    pub fn with_hands(
        overlay: Arc<dyn Overlay>,
        connector: Connector,
        hands: impl Fn() -> Box<dyn Hands> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Self::holding_every(overlay, connector, hands, HOLDING_EVERY)
    }

    /// `with_hands`, saying a held action still waits every `every`.
    pub(crate) fn holding_every(
        overlay: Arc<dyn Overlay>,
        connector: Connector,
        hands: impl Fn() -> Box<dyn Hands> + Send + Sync + 'static,
        every: Duration,
    ) -> Arc<Self> {
        Self::build(overlay, connector, hands, every, LocalMcp::empty())
    }

    fn build(
        overlay: Arc<dyn Overlay>,
        connector: Connector,
        hands: impl Fn() -> Box<dyn Hands> + Send + Sync + 'static,
        every: Duration,
        local_mcp: LocalMcp,
    ) -> Arc<Self> {
        Arc::new(Self {
            overlay,
            hands: Box::new(hands),
            connector,
            stops: watch::Sender::new(0),
            sessions: AtomicU64::new(0),
            asked: AtomicBool::new(false),
            held: watch::Sender::new(None),
            holding_every: every,
            access: watch::Sender::new(Access::ALL),
            local_mcp,
        })
    }

    /// Local MCP servers managed on this computer.
    pub fn local_mcp(&self) -> &LocalMcp {
        &self.local_mcp
    }

    /// Sets what the user lets the assistant do here, for the requests
    /// still to come and for the server to hear.
    pub fn set_access(&self, access: Access) {
        self.access.send_replace(access);
    }

    /// Follows what the user lets the assistant do here.
    pub fn access(&self) -> watch::Receiver<Access> {
        self.access.subscribe()
    }

    /// Stop: the action running now stops at its next key, and every
    /// session running now ends at its next request.
    pub fn stop(&self) {
        hands::abort();
        self.stops.send_modify(|stops| *stops += 1);
        self.held.send_replace(None);
        self.overlay.stopped();
    }

    /// The person took over the mouse or keyboard: the action running now
    /// stops at its next key, and the next one waits until `go_on`. Nothing
    /// changes while something else holds it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn pause(&self) {
        hands::abort();

        let paused = self.held.send_if_modified(|held| {
            if held.is_some() {
                return false;
            }

            *held = Some(Held::Paused);
            true
        });

        if paused {
            log::info!("the user took over: the assistant pauses");
            self.overlay.held(Some(Held::Paused));
        }
    }

    /// The person said to go on, or asked something new: a paused task
    /// goes on. Says whether it was paused.
    pub fn go_on(&self) -> bool {
        let resumed = self.held.send_if_modified(|held| {
            if *held != Some(Held::Paused) {
                return false;
            }

            *held = None;
            true
        });

        if resumed {
            log::info!("the assistant goes on");
            self.overlay.held(None);
        }

        resumed
    }

    /// The person typed `text` in the chat while a task runs: when it only
    /// says to go on, as "go on" or "continue" does, a paused task goes on.
    /// Says whether it did, so the chat sends nothing more.
    pub fn go_on_if_said(&self, text: &str) -> bool {
        thingy_live::goes_on(text) && self.go_on()
    }

    /// Follows how many times Stop was pressed, by any way: the button,
    /// Escape, or live mode stopping a turn.
    pub fn stops_seen(&self) -> watch::Receiver<u64> {
        self.stops.subscribe()
    }

    /// Waits while a pause holds the next action: until the person goes on
    /// or presses Stop (since `started`). With `holds`, says it still waits
    /// on `send` every `holding_every`. A request that comes meanwhile, or
    /// the end of the stream, ends the wait: the action is dropped.
    async fn hold(
        &self,
        started: u64,
        holds: bool,
        send: &mut (impl AsyncWrite + Unpin),
        requests: &mut mpsc::Receiver<io::Result<Request>>,
    ) -> io::Result<Hold> {
        loop {
            let going = async {
                match holds {
                    true => timeout(self.holding_every, self.until_going(started))
                        .await
                        .ok(),
                    false => Some(self.until_going(started).await),
                }
            };

            tokio::select! {
                biased;
                request = requests.recv() => {
                    return request.transpose().map(Hold::Dropped);
                }
                going = going => match going {
                    Some(true) => return Ok(Hold::Go),
                    Some(false) => return Ok(Hold::Stopped),
                    None => {
                        log::debug!("an action waits for the user; telling the server");
                        write_frame(send, &Reply::Holding { held: Held::Paused }).await?;
                    }
                },
            }
        }
    }

    /// Waits while a pause holds the next action. False when Stop was
    /// pressed meanwhile, since `started`.
    async fn until_going(&self, started: u64) -> bool {
        let mut held = self.held.subscribe();
        let mut stops = self.stops.subscribe();

        loop {
            if self.stops() != started {
                return false;
            }

            if *held.borrow_and_update() != Some(Held::Paused) {
                return true;
            }

            tokio::select! {
                changed = held.changed() => if changed.is_err() { return true },
                changed = stops.changed() => if changed.is_err() { return true },
            }
        }
    }

    /// Asks the system for each permission the assistant needs and does not
    /// have, and shows the main window's prompt for them. Only the first
    /// call of a launch asks; the rest do nothing. Blocks.
    pub fn ask_access(&self) {
        if self.asked.swap(true, Ordering::Relaxed) {
            return;
        }

        for permission in hands::missing(hands::permissions()) {
            hands::prompt(permission);
            self.overlay.missing(permission);
        }
    }

    fn stops(&self) -> u64 {
        *self.stops.borrow()
    }

    /// Serves one stream until the server finishes it, Stop ends it or it
    /// fails. The overlay is hidden whichever way it ends. `link` is the
    /// desktop link the stream came on, which a command with secrets opens
    /// its tunnels on.
    pub async fn serve(
        &self,
        send: impl AsyncWrite + Unpin,
        mut recv: impl AsyncRead + Unpin,
        link: Option<&Connection>,
    ) -> anyhow::Result<Ending> {
        let first = match read_frame::<Request>(&mut recv).await? {
            Some(first) => first,
            None => return Ok(Ending::Finished),
        };

        // A stdio MCP server's stream carries its own bytes from here on. It
        // runs a program, so it needs the commands group.
        let access = *self.access.borrow();

        if matches!(
            first,
            Request::McpStdio { .. } | Request::RunWithSecrets { .. }
        ) && let Some(refused) = refused(&first, access)
        {
            let mut send = send;
            write_frame(&mut send, &refused).await?;
            return Ok(Ending::Finished);
        }

        // A command with secrets needs the link for its tunnels, and is
        // the stream's one request.
        if let Request::RunWithSecrets {
            command,
            cwd,
            timeout_secs,
            secrets,
        } = &first
        {
            let reply = match link {
                Some(link) => {
                    let open = super::tunnel::opener(link.clone(), secrets.tunnel.clone());
                    super::tunnel::run(command, cwd.as_deref(), *timeout_secs, secrets, open).await
                }
                None => Reply::Failed {
                    reason: "Secrets need the desktop link, which this request did not come on."
                        .into(),
                    missing: None,
                },
            };
            let mut send = send;
            write_frame(&mut send, &reply).await?;
            return Ok(Ending::Finished);
        }

        if let Request::McpStdio { command, args, env } = first {
            super::mcp::bridge(&command, &args, env, send, recv).await?;
            return Ok(Ending::Finished);
        }

        if let Request::McpCall {
            server,
            tool,
            arguments_json,
        } = first
        {
            let reply = match self.local_mcp.call(&server, &tool, &arguments_json).await {
                Ok((content, is_error)) => {
                    let content = content
                        .into_iter()
                        .map(|block| match block {
                            LocalMcpContent::Text(text) => {
                                LocalMcpContent::Text(super::sessions::scrub(text))
                            }
                            other => other,
                        })
                        .collect();
                    Reply::McpResult { content, is_error }
                }
                Err(reason) => Reply::Failed {
                    reason: super::sessions::scrub(reason),
                    missing: None,
                },
            };
            let mut send = send;
            write_frame(&mut send, &reply).await?;
            return Ok(Ending::Finished);
        }

        if let Request::AllowLocalMcpTool { server, tool } = first {
            let reply = match self.local_mcp.allow_tool(&server, &tool) {
                Ok(()) => Reply::Done {
                    detail: format!("Allowed {tool}."),
                },
                Err(reason) => Reply::Failed {
                    reason,
                    missing: None,
                },
            };
            let mut send = send;
            write_frame(&mut send, &reply).await?;
            return Ok(Ending::Finished);
        }

        // Requests are read apart from the session, so one that comes while
        // an action waits for the user is seen.
        let (sender, mut requests) = mpsc::channel(1);
        let reading = async move {
            // Until the stream ends, fails or the session is over.
            while let Some(read) = read_frame::<Request>(&mut recv).await.transpose() {
                let failed = read.is_err();

                if sender.send(read).await.is_err() || failed {
                    break;
                }
            }

            drop(sender);
            pending().await
        };

        tokio::select! {
            ending = self.session(send, first, &mut requests) => ending,
            ending = reading => ending,
        }
    }

    async fn session(
        &self,
        mut send: impl AsyncWrite + Unpin,
        first: Request,
        requests: &mut mpsc::Receiver<io::Result<Request>>,
    ) -> anyhow::Result<Ending> {
        let id = self.sessions.fetch_add(1, Ordering::Relaxed) + 1;
        let _shown = Shown {
            overlay: &*self.overlay,
            id,
        };
        let hands = Arc::new(Mutex::new((self.hands)()));
        let mut started = self.stops();
        // What the user asked for, from `Begin`: none before it.
        let mut goal = String::new();
        // Whether the server reads `Holding`, from `Begin`.
        let mut holds = false;
        // A request that came while an action waited for the user, or the
        // stream's first.
        let mut next = Some(first);
        // Where the overlay says the work is, once shown.
        let mut place = None;
        // Whether `Begin` came: a later one does not start the task over.
        let mut begun = false;

        loop {
            let request = match next.take() {
                Some(request) => request,
                None => match requests.recv().await.transpose()? {
                    Some(request) => request,
                    None => break,
                },
            };
            // A Stop pressed before this task began was for another. A
            // later Begin, as when the planner changes where it works, is
            // part of the task and stops with it.
            let begins = !begun && matches!(request, Request::Begin { .. });

            if !begins && self.stops() != started {
                write_frame(&mut send, &Reply::Stopped {}).await?;
                return Ok(Ending::Stopped);
            }

            let access = *self.access.borrow();

            if let Some(refused) = refused(&request, access) {
                log::warn!("refused a request the user does not allow on this Mac");
                write_frame(&mut send, &refused).await?;
                continue;
            }

            // The person took over: the action waits for them.
            if acts(&request) {
                match self.hold(started, holds, &mut send, requests).await? {
                    Hold::Go => {}
                    Hold::Stopped => {
                        write_frame(&mut send, &Reply::Stopped {}).await?;
                        return Ok(Ending::Stopped);
                    }
                    Hold::Dropped(None) => {
                        log::info!("the server ended the session while an action waited");
                        break;
                    }
                    Hold::Dropped(Some(request)) => {
                        log::info!("the server moved on while an action waited; dropped it");
                        let dropped = Reply::Failed {
                            reason: "Not done: the assistant moved on while it waited for the \
                                     user."
                                .into(),
                            missing: None,
                        };
                        write_frame(&mut send, &dropped).await?;
                        next = Some(request);
                        continue;
                    }
                }
            }

            let reply = match request {
                Request::Begin {
                    goal: asked,
                    holds: reads,
                    work,
                } => {
                    // A Stop pressed before this task is not for it.
                    if !begun {
                        started = self.stops();
                    }

                    begun = true;
                    // The background's target is the app the first action
                    // uses or opens; until then the task reads the app in front.
                    let mode = background::begin(work);
                    log::info!("the assistant works {}", mode.work);
                    self.overlay.begin(id, &asked);
                    goal = asked;
                    holds = reads;
                    self.show_place(&mut place);

                    for permission in hands::missing(hands::permissions()) {
                        self.overlay.missing(permission);
                    }

                    Reply::Done {
                        detail: "Showing that the assistant is at work.".into(),
                    }
                }
                Request::End {} => {
                    background::end();
                    self.overlay.end(id);
                    Reply::Done {
                        detail: "Done with the Mac.".into(),
                    }
                }
                Request::ConnectApp { slug, add } => match (self.connector)(slug, add).await {
                    Ok(()) => Reply::Done {
                        detail: "Connected.".into(),
                    },
                    Err(reason) => Reply::Failed {
                        reason,
                        missing: None,
                    },
                },
                // Homebrew needs no permission and shows no overlay; an
                // install runs for minutes, so off the async workers.
                Request::BrewSearch { query } => {
                    blocking(move || super::brew::search(&query)).await
                }
                Request::BrewInstall { name, cask } => {
                    blocking(move || super::brew::install(&name, cask)).await
                }
                // Reading a file to send the user needs no permission and shows no overlay.
                Request::ReadFile { path } => blocking(move || super::files::read(&path)).await,
                // Saving needs no permission either: the user allowed this one save on the server.
                Request::SaveFile {
                    path,
                    data,
                    overwrite,
                } => blocking(move || super::files::save(&path, &data.0, overwrite)).await,
                // A command needs no permission and shows no overlay.
                Request::RunCommand {
                    command,
                    cwd,
                    timeout_secs,
                } => super::shell::run(&command, cwd.as_deref(), timeout_secs).await,
                // A command session is a command too: no permission, no overlay.
                Request::StartSession { command, cwd } => {
                    super::sessions::start(&command, cwd.as_deref()).await
                }
                Request::ReadSession { session, wait_ms } => {
                    super::sessions::read(session, wait_ms).await
                }
                Request::WriteSession { session, text } => {
                    super::sessions::write(session, &text).await
                }
                Request::StopSession { session } => super::sessions::stop(session),
                #[cfg(unix)]
                Request::AwaitCommand { watch } => super::leftovers::wait(watch).await,
                request => match too_wide(&request, &goal) {
                    Some(refused) => refused,
                    None => {
                        let reply = self.handle(&hands, request).await;
                        // An action may have moved the work to another app.
                        self.show_place(&mut place);
                        reply
                    }
                },
            };

            write_frame(&mut send, &reply).await?;
        }

        Ok(Ending::Finished)
    }

    /// Tells the overlay where the work is when that changed since `shown`.
    fn show_place(&self, shown: &mut Option<Place>) {
        let now = Place::now();

        if shown.as_ref() != Some(&now) {
            self.overlay.working(now.clone());
            *shown = Some(now);
        }
    }

    /// Runs `request` on the session's hands, off the async workers.
    async fn handle(&self, hands: &Arc<Mutex<Box<dyn Hands>>>, request: Request) -> Reply {
        let hands = hands.clone();
        let handled = spawn_blocking(move || {
            let mut hands = hands.lock().unwrap_or_else(PoisonError::into_inner);
            hands.handle(request)
        })
        .await
        .unwrap_or_else(|e| {
            Reply::Failed {
                reason: format!("The request failed on this computer: {e}"),
                missing: None,
            }
            .into()
        });
        let Handled { reply, at } = handled;

        // In the background the spot is in a window behind the user's: a
        // ring there would sit on their own window.
        if let Some(at) = at
            && !background::mode().background()
        {
            self.overlay.point(at);
        }

        if let Reply::Failed {
            missing: Some(permission),
            ..
        } = &reply
        {
            self.overlay.missing(*permission);
        }

        reply
    }
}

/// The refusal for a key that closes more than the front tab, such as
/// `cmd+q`, when `goal` does not ask for that much. Keys inside `Act` count.
fn too_wide(request: &Request, goal: &str) -> Option<Reply> {
    let press = match request {
        Request::Key { press } => press,
        Request::Act { action, .. } => match &**action {
            Request::Key { press } => press,
            _ => return None,
        },
        _ => return None,
    };
    let closes = press.closes_more()?;

    if closes.asked_in(goal) {
        return None;
    }

    log::warn!("refused {press} from the assistant: it {closes} and the user did not ask for that");
    Some(Reply::Failed {
        reason: format!(
            "Refused {press}: it {closes}, and the user did not ask for that. Close one tab \
             with cmd+w after checking it is the one they named, or ask them."
        ),
        missing: None,
    })
}

/// The refusal for `request` when `access` leaves out its group: commands,
/// files and Homebrew, or the screen. Signing in to an app and ending a
/// session need neither.
fn refused(request: &Request, access: Access) -> Option<Reply> {
    let reason = match request {
        Request::ConnectApp { .. }
        | Request::McpCall { .. }
        | Request::AllowLocalMcpTool { .. }
        | Request::End {} => return None,
        Request::RunCommand { .. }
        | Request::RunWithSecrets { .. }
        | Request::StartSession { .. }
        | Request::ReadSession { .. }
        | Request::WriteSession { .. }
        | Request::StopSession { .. }
        | Request::AwaitCommand { .. }
        | Request::ReadFile { .. }
        | Request::SaveFile { .. }
        | Request::BrewSearch { .. }
        | Request::BrewInstall { .. }
        | Request::McpStdio { .. } => {
            if access.commands {
                return None;
            }

            "Not done: the user does not let Thingy run commands or use files on this Mac. \
             Tell them it needs Run commands and use files, in Thingy's Settings."
        }
        _ => {
            if access.screen {
                return None;
            }

            "Not done: the user does not let Thingy see the screen or use the mouse and \
             keyboard on this Mac. Do not try again; tell them it needs See and control the \
             screen, in Thingy's Settings."
        }
    };

    Some(Reply::Failed {
        reason: reason.into(),
        missing: None,
    })
}

/// Whether `request` changes something on the Mac, rather than reading it.
fn acts(request: &Request) -> bool {
    matches!(
        request,
        Request::Click { .. }
            | Request::Type { .. }
            | Request::Key { .. }
            | Request::Scroll { .. }
            | Request::Open { .. }
            | Request::Act { .. }
            | Request::BrowserOpen { .. }
            | Request::BrowserClick { .. }
            | Request::BrowserType { .. }
    )
}

/// Runs `work` off the async workers, failing when it panics.
async fn blocking(work: impl FnOnce() -> Reply + Send + 'static) -> Reply {
    spawn_blocking(work)
        .await
        .unwrap_or_else(|e| Reply::Failed {
            reason: format!("The request failed on this computer: {e}"),
            missing: None,
        })
}

/// How waiting for the person to go on ended.
enum Hold {
    Go,
    Stopped,
    /// The server sent this request, or ended the stream when `None`,
    /// instead of waiting: the action does not run.
    Dropped(Option<Request>),
}

/// How a session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// The server finished the stream.
    Finished,
    /// The person pressed Stop; the app finishes the stream.
    Stopped,
}

/// Serves each stream the server opens on `connection` as a session, until
/// the connection closes. Sessions still running then end with it.
pub async fn serve(connection: &Connection, desktop: Arc<Desktop>) -> String {
    let mut sessions = JoinSet::new();
    // Command sessions belong to the server on the other end.
    let _commands = StopCommands;

    loop {
        tokio::select! {
            accepted = connection.accept_bi() => {
                let (mut send, recv) = match accepted {
                    Ok(stream) => stream,
                    Err(e) => return e.to_string(),
                };
                let desktop = desktop.clone();
                let link = connection.clone();
                sessions.spawn(async move {
                    match desktop.serve(&mut send, recv, Some(&link)).await {
                        Ok(Ending::Finished | Ending::Stopped) => {
                            if let Err(e) = send.finish() {
                                log::debug!("finishing a desktop session: {e}");
                            }
                        }
                        Err(e) => log::warn!("a desktop session failed: {e:#}"),
                    }
                });
            }
            Some(done) = sessions.join_next() => {
                if let Err(e) = done {
                    log::warn!("a desktop session panicked: {e}");
                }
            }
        }
    }
}

/// Stops the command sessions when the link ends, however it ends.
struct StopCommands;

impl Drop for StopCommands {
    fn drop(&mut self) {
        super::sessions::stop_all();
    }
}

/// Hides a session's overlay when it ends, however it ends.
struct Shown<'a> {
    overlay: &'a dyn Overlay,
    id: SessionId,
}

impl Drop for Shown<'_> {
    fn drop(&mut self) {
        background::end();
        self.overlay.end(self.id);
    }
}
