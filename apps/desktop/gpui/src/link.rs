//! The way to the server from GPUI: the core's `Thingy`, on a Tokio
//! runtime of its own, since iroh and HTTP need Tokio's reactor and GPUI's
//! executor is not Tokio. A view starts a call with `Link::run` and awaits
//! its result on the foreground, where it updates its state.
//!
//! This app reads the Tauri app's key and saved state and never writes
//! them, so the two can run side by side while this one is built. The
//! notices are left to the Tauri app.

use gpui_kit::{App, Global};
use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use thingy_desktop_core::{
    address::ServerChoice,
    error::{DesktopError, Result as CoreResult, unknown_op},
    events::{CoreEvent, Events},
    identity,
    link::LOCAL_SERVER,
    state::{LinkState, StateFile},
    thingy::{Chats, Setup, Thingy},
};
use thingy_proto::{DeleteSession, ListActiveRuns, PinSession, RenameSession, Session};
use tokio::{runtime::Runtime, sync::broadcast};

/// The Tauri app's identifier, which names its data folder.
const APP_ID: &str = "com.flashmind.thingy.desktop";
/// A development build reaches the server on this computer when it has no
/// other address, as the Tauri app's does.
const LOCAL_DEFAULT: Option<&str> = if cfg!(debug_assertions) {
    Some(LOCAL_SERVER)
} else {
    None
};

/// How long a call may take before the view says it failed. The Tauri app
/// gives a call 45 seconds and reaching the server 15.
const CALL_TIMEOUT: Duration = Duration::from_secs(20);

/// Why there is no chat list to show.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unavailable {
    #[error("Open Thingy once to set it up")]
    NotSetUp,
    #[error("No assistant yet")]
    NoServer,
    #[error("Signed out")]
    SignedOut,
    /// The call failed; the log has why.
    #[error("Could not reach your assistant")]
    Failed,
}

/// Whether this app is signed in, and signed out by hand (`status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub link: LinkState,
    pub signed_out: bool,
}

/// The Tokio runtime and the connection, made once at launch.
pub struct Link {
    runtime: Runtime,
    thingy: Result<Arc<Thingy>, Unavailable>,
    /// Sample chats instead of the server's, to look at the window on a
    /// computer with no assistant (`THINGY_SAMPLE=1`, driver builds only).
    sample: bool,
}

/// The Tauri app's data folder, whose key and state this app reads.
pub fn data_dir() -> anyhow::Result<PathBuf> {
    identity::data_dir(APP_ID)
}

impl Global for Link {}

impl Link {
    /// Reads the key and the saved state, and starts `Thingy` with them.
    /// Reaches nothing yet.
    pub fn start() -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("thingy-link")
            .enable_all()
            .build()?;
        let dir = data_dir()?;
        let thingy = {
            let _inside = runtime.enter();
            thingy(&dir)?
        };

        Ok(Self {
            runtime,
            thingy,
            sample: cfg!(feature = "driver") && std::env::var_os("THINGY_SAMPLE").is_some(),
        })
    }

    /// Whether this app is signed in now.
    pub fn status(&self) -> Status {
        match &self.thingy {
            _ if self.sample => Status {
                link: LinkState::Linked,
                signed_out: false,
            },
            Ok(thingy) => Status {
                link: thingy.link_state(),
                signed_out: thingy.signed_out(),
            },
            Err(_) => Status {
                link: LinkState::Unlinked,
                signed_out: false,
            },
        }
    }

    /// What the core says as it happens, none without a connection.
    pub fn events(&self) -> Option<broadcast::Receiver<CoreEvent>> {
        self.thingy
            .as_ref()
            .ok()
            .map(|thingy| thingy.events().subscribe())
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Runs `work` with the connection on the Tokio runtime. Await the
    /// result from a foreground task.
    pub fn run<W, F, T>(
        &self,
        work: W,
    ) -> impl Future<Output = Result<T, Unavailable>> + use<W, F, T>
    where
        W: FnOnce(Arc<Thingy>) -> F,
        F: Future<Output = CoreResult<T>> + Send + 'static,
        T: Send + 'static,
    {
        let task = self.thingy.clone().map(|thingy| {
            let work = work(thingy.clone());
            let task = self
                .runtime
                .spawn(async move { tokio::time::timeout(CALL_TIMEOUT, work).await });
            (thingy, task)
        });

        async move {
            let (thingy, task) = task?;

            match task.await {
                Ok(Ok(Ok(done))) => Ok(done),
                Ok(Ok(Err(e))) => Err(unavailable(&thingy, e)),
                Ok(Err(_)) => {
                    log::warn!("the server did not answer in {CALL_TIMEOUT:?}");
                    Err(Unavailable::Failed)
                }
                Err(e) => {
                    log::warn!("a call to the server stopped: {e}");
                    Err(Unavailable::Failed)
                }
            }
        }
    }

    /// The chats, newest first.
    pub fn chats(&self) -> impl Future<Output = Result<Vec<Session>, Unavailable>> + use<> {
        let sample = self.sample.then(sample_chats);
        let chats = self.run(|thingy| async move { thingy.sessions().await });

        async move {
            match sample {
                Some(sample) => Ok(sample),
                None => chats.await,
            }
        }
    }

    /// The chats with a reply coming, started on any device, by session id;
    /// none from a server too old to say.
    pub fn active_runs(&self) -> impl Future<Output = Vec<String>> + use<> {
        let runs = self.run(|thingy| async move {
            match thingy.call(ListActiveRuns {}).await {
                Ok(runs) => Ok(runs.into_iter().map(|run| run.session_id).collect()),
                Err(e) if unknown_op(&e) => Ok(Vec::new()),
                Err(e) => Err(e),
            }
        });
        let sample = self.sample;

        async move {
            match sample {
                true => Vec::new(),
                false => runs.await.unwrap_or_default(),
            }
        }
    }

    pub fn pin(
        &self,
        id: String,
        pinned: bool,
    ) -> impl Future<Output = Result<(), Unavailable>> + use<> {
        self.run(move |thingy| async move { thingy.call(PinSession { id, pinned }).await })
    }

    pub fn rename(
        &self,
        id: String,
        title: String,
    ) -> impl Future<Output = Result<(), Unavailable>> + use<> {
        self.run(move |thingy| async move { thingy.call(RenameSession { id, title }).await })
    }

    /// Deletes chat `id` for good; the bar stops opening it.
    pub fn delete(&self, id: String) -> impl Future<Output = Result<(), Unavailable>> + use<> {
        self.run(move |thingy| async move {
            thingy.call(DeleteSession { id: id.clone() }).await?;

            if thingy.session().as_deref() == Some(id.as_str()) {
                thingy.set_session(None);
            }

            Ok(())
        })
    }

    /// Runs `work` with the connection on the Tokio runtime, with no time
    /// limit of its own, and gives back its error as the user reads it, for
    /// a view that shows why it failed as the Tauri app does.
    pub fn call<W, F, T>(&self, work: W) -> impl Future<Output = Result<T, String>> + use<W, F, T>
    where
        W: FnOnce(Arc<Thingy>) -> F,
        F: Future<Output = CoreResult<T>> + Send + 'static,
        T: Send + 'static,
    {
        let task = self
            .thingy
            .clone()
            .map(|thingy| self.runtime.spawn(work(thingy)));

        async move {
            match task.map_err(|e| e.to_string())?.await {
                Ok(done) => done.map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            }
        }
    }

    /// The address this app talks to and where it came from, None while it
    /// has none or is not set up.
    pub fn address(&self) -> Option<ServerChoice> {
        self.thingy
            .as_ref()
            .ok()
            .and_then(|thingy| thingy.address())
    }
}

/// Made-up chats for `THINGY_SAMPLE`.
fn sample_chats() -> Vec<Session> {
    const TITLES: [&str; 7] = [
        "Weekly plan",
        "Trip to Lisbon",
        "Reading list for winter",
        "Fix the bike's brakes",
        "Gift ideas for Sam",
        "Morning brief",
        "Quarterly taxes",
    ];

    TITLES
        .iter()
        .zip(0_i64..)
        .map(|(title, n)| Session {
            id: format!("0000000{n}-0000-4000-8000-000000000000"),
            title: (*title).to_owned(),
            pinned: n == 0,
            updated_at: 1_800_000_000_000 - n * 3_600_000,
        })
        .collect()
}

/// The connection with the Tauri app's key and saved state, or why there is
/// none. Its copy of the chats is its own and stays empty, so the chats come
/// from the server.
fn thingy(dir: &Path) -> anyhow::Result<Result<Arc<Thingy>, Unavailable>> {
    let Some(identity) = identity::load(&dir.join("identity.key"))? else {
        return Ok(Err(Unavailable::NotSetUp));
    };
    let (thingy, _notices) = Thingy::start(Setup {
        identity,
        server: true,
        file: StateFile::read_only(dir.join("state.json")),
        chats: Chats::load(dir.join("gpui").join("sync")),
        events: Events::new(),
        local: LOCAL_DEFAULT,
        version: env!("CARGO_PKG_VERSION"),
    });

    Ok(Ok(thingy))
}

/// Why a call failed, as the view says it.
fn unavailable(thingy: &Thingy, e: DesktopError) -> Unavailable {
    match e {
        DesktopError::NoServer => Unavailable::NoServer,
        DesktopError::Unlinked if thingy.signed_out() => Unavailable::SignedOut,
        DesktopError::Unlinked => Unavailable::NotSetUp,
        e => {
            log::warn!("a call to the server failed: {e}");
            Unavailable::Failed
        }
    }
}
