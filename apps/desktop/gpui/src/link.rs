//! The way to the server from GPUI: the core's `Thingy`, on a Tokio
//! runtime of its own, since iroh and HTTP need Tokio's reactor and GPUI's
//! executor is not Tokio. A view starts a call with `Link::run` and awaits
//! its result on the foreground, where it updates its state.
//!
//! This app reads the Tauri app's key and saved state and never writes
//! them, so the two can run side by side while this one is built. The saved
//! state is read once, at launch, and the notices are left to the Tauri app.

use gpui_kit::{App, Global};
use std::{future::Future, path::Path, sync::Arc, time::Duration};
use thingy_desktop_core::{
    error::{DesktopError, Result as CoreResult},
    events::Events,
    identity,
    link::LOCAL_SERVER,
    state::{Saved, StateFile},
    thingy::{Chats, Setup, Thingy},
};
use thingy_proto::Session;
use tokio::runtime::Runtime;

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

/// The Tokio runtime and the connection, made once at launch.
pub struct Link {
    runtime: Runtime,
    thingy: Result<Arc<Thingy>, Unavailable>,
    saved: Saved,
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
        let dir = identity::data_dir(APP_ID)?;
        let saved = StateFile::new(dir.join("state.json")).load();
        let thingy = {
            let _inside = runtime.enter();
            thingy(&dir)?
        };

        Ok(Self {
            runtime,
            thingy,
            saved,
        })
    }

    /// The Tauri app's saved state, as it was at launch.
    pub fn saved(&self) -> &Saved {
        &self.saved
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
        self.run(|thingy| async move { thingy.sessions().await })
    }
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
