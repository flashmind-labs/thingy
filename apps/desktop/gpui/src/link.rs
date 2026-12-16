//! The way to the server from GPUI. The server's client runs on a Tokio
//! runtime of its own, since iroh and HTTP need Tokio's reactor and GPUI's
//! executor is not Tokio; a view starts a call with `Link::run` and awaits
//! its result on the foreground, where it updates its state.
//!
//! This app reads the Tauri app's key and saved state and never writes
//! them, so the two can run side by side while this one is built. The saved
//! state is read once, at launch.

use gpui_kit::{App, Global};
use std::{future::Future, path::Path, sync::Arc, time::Duration};
use thingy_desktop_core::{
    identity,
    link::{self, LOCAL_SERVER},
    state::{Saved, StateFile},
};
use thingy_proto::{Session, client::Client};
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

/// The Tokio runtime and the server's client, made once at launch.
pub struct Link {
    runtime: Runtime,
    client: Result<Arc<Client>, Unavailable>,
    saved: Saved,
}

impl Global for Link {}

impl Link {
    /// Reads the key and the saved address, and makes the client for them.
    /// Reaches nothing yet.
    pub fn start() -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("thingy-link")
            .enable_all()
            .build()?;
        let dir = identity::data_dir(APP_ID)?;
        let saved = StateFile::new(dir.join("state.json")).load();
        let client = {
            let _inside = runtime.enter();
            client(&dir, &saved)?
        };

        Ok(Self {
            runtime,
            client,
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

    /// Runs `work` with the client on the Tokio runtime. Await the result
    /// from a foreground task.
    pub fn run<W, F, T>(
        &self,
        work: W,
    ) -> impl Future<Output = Result<T, Unavailable>> + use<W, F, T>
    where
        W: FnOnce(Arc<Client>) -> F,
        F: Future<Output = anyhow::Result<T>> + Send + 'static,
        T: Send + 'static,
    {
        let task = self.client.clone().map(|client| {
            let work = work(client);
            self.runtime
                .spawn(async move { tokio::time::timeout(CALL_TIMEOUT, work).await })
        });

        async move {
            match task?.await {
                Ok(Ok(Ok(done))) => Ok(done),
                Ok(Ok(Err(e))) => {
                    log::warn!("a call to the server failed: {e:#}");
                    Err(Unavailable::Failed)
                }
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

    /// The server's chats.
    pub fn chats(&self) -> impl Future<Output = Result<Vec<Session>, Unavailable>> + use<> {
        self.run(|client| async move { link::list_chats(&client).await })
    }
}

/// The client for the saved address, or why there is none.
fn client(dir: &Path, saved: &Saved) -> Result<Result<Arc<Client>, Unavailable>, anyhow::Error> {
    let Some(identity) = identity::load(&dir.join("identity.key"))? else {
        return Ok(Err(Unavailable::NotSetUp));
    };

    if saved.signed_out {
        return Ok(Err(Unavailable::SignedOut));
    }

    let Some(choice) = link::server_choice(saved.assistant.as_ref(), LOCAL_DEFAULT) else {
        return Ok(Err(Unavailable::NoServer));
    };

    Ok(Ok(Arc::new(link::client_at(
        &choice.address,
        &identity,
        env!("CARGO_PKG_VERSION"),
    )?)))
}
