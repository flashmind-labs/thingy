//! One session per stream the server opens: a request, then its reply, in
//! turn until the server finishes the stream. `Begin` shows the overlay and
//! `End` hides it, as does the stream ending or failing. Stop in the overlay
//! ends the session: its next request is answered `Stopped`. `ConnectApp`
//! needs no `Begin`: it runs the Apps page's sign-in and shows no overlay.
//! Nor do the Homebrew requests. A key that closes more than the front tab
//! (`KeyPress::closes_more`) is refused unless the session's goal, the
//! user's own words, asks for that much.

use super::hands::{self, Handled, Hands, Spot};
use std::{
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use thingy_proto::desktop::{Permission, Reply, Request, read_frame, write_frame};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::watch,
    task::spawn_blocking,
};

/// A session, numbered from the app's start.
pub(crate) type SessionId = u64;

/// What the person sees while the assistant works.
pub(crate) trait Overlay: Send + Sync + 'static {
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
}

/// Signs in to app `slug` through this computer, as the Apps page does, for
/// `Request::ConnectApp`; `add` signs in another account. It finishes once
/// the app is connected, or with why it is not.
pub(crate) type Connector = Box<
    dyn Fn(String, bool) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> + Send + Sync,
>;

/// The app's side of the desktop link: the overlay, Stop, and the hands
/// each session gets.
pub(crate) struct Desktop {
    overlay: Arc<dyn Overlay>,
    hands: Box<dyn Fn() -> Box<dyn Hands> + Send + Sync>,
    connector: Connector,
    /// How many times Stop was pressed. A session started before the
    /// latest press is over.
    stops: watch::Sender<u64>,
    sessions: AtomicU64,
    /// Whether `ask_access` asked already in this launch.
    asked: AtomicBool,
    /// Whether live mode is on, so the screen is pushed as it changes.
    live: watch::Sender<bool>,
}

impl Desktop {
    /// This computer's desktop, shown through `overlay`, signing in to apps
    /// with `connector`.
    pub(crate) fn new(overlay: Arc<dyn Overlay>, connector: Connector) -> Arc<Self> {
        Self::with_hands(overlay, connector, hands::new)
    }

    pub(crate) fn with_hands(
        overlay: Arc<dyn Overlay>,
        connector: Connector,
        hands: impl Fn() -> Box<dyn Hands> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            overlay,
            hands: Box::new(hands),
            connector,
            stops: watch::Sender::new(0),
            sessions: AtomicU64::new(0),
            asked: AtomicBool::new(false),
            live: watch::Sender::new(false),
        })
    }

    /// Live mode started or ended: while it is on, a linked app pushes the
    /// screen to its server as it changes.
    pub(crate) fn set_live(&self, on: bool) {
        self.live
            .send_if_modified(|live| std::mem::replace(live, on) != on);
    }

    /// Follows whether live mode is on.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn live(&self) -> watch::Receiver<bool> {
        self.live.subscribe()
    }

    /// Stop: every session running now ends at its next request.
    pub(crate) fn stop(&self) {
        self.stops.send_modify(|stops| *stops += 1);
        self.overlay.stopped();
    }

    /// Asks the system for each permission the assistant needs and does not
    /// have, and shows the main window's prompt for them. Only the first
    /// call of a launch asks; the rest do nothing. Blocks.
    pub(crate) fn ask_access(&self) {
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
    /// fails. The overlay is hidden whichever way it ends.
    pub(crate) async fn serve(
        &self,
        mut send: impl AsyncWrite + Unpin,
        mut recv: impl AsyncRead + Unpin,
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

        while let Some(request) = read_frame::<Request>(&mut recv).await? {
            // A Stop pressed before this task began was for another.
            let begins = matches!(request, Request::Begin { .. });

            if !begins && self.stops() != started {
                write_frame(&mut send, &Reply::Stopped {}).await?;
                return Ok(Ending::Stopped);
            }

            let reply = match request {
                Request::Begin { goal: asked } => {
                    // A Stop pressed before this task is not for it.
                    started = self.stops();
                    self.overlay.begin(id, &asked);
                    goal = asked;

                    for permission in hands::missing(hands::permissions()) {
                        self.overlay.missing(permission);
                    }

                    Reply::Done {
                        detail: "Showing that the assistant is at work.".into(),
                    }
                }
                Request::End {} => {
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
                // A command needs no permission and shows no overlay.
                Request::RunCommand {
                    command,
                    cwd,
                    timeout_secs,
                } => super::shell::run(&command, cwd.as_deref(), timeout_secs).await,
                request => match too_wide(&request, &goal) {
                    Some(refused) => refused,
                    None => self.handle(&hands, request).await,
                },
            };

            write_frame(&mut send, &reply).await?;
        }

        Ok(Ending::Finished)
    }

    /// Runs `request` on the session's hands, off the async workers.
    async fn handle(&self, hands: &Arc<Mutex<Box<dyn Hands>>>, request: Request) -> Reply {
        let hands = hands.clone();
        let handled = spawn_blocking(move || {
            hands
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .handle(request)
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

        if let Some(at) = at {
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

/// Runs `work` off the async workers, failing when it panics.
async fn blocking(work: impl FnOnce() -> Reply + Send + 'static) -> Reply {
    spawn_blocking(work)
        .await
        .unwrap_or_else(|e| Reply::Failed {
            reason: format!("The request failed on this computer: {e}"),
            missing: None,
        })
}

/// How a session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ending {
    /// The server finished the stream.
    Finished,
    /// The person pressed Stop; the app finishes the stream.
    Stopped,
}

/// Hides a session's overlay when it ends, however it ends.
struct Shown<'a> {
    overlay: &'a dyn Overlay,
    id: SessionId,
}

impl Drop for Shown<'_> {
    fn drop(&mut self) {
        self.overlay.end(self.id);
    }
}
