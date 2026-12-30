//! Each user's Tailscale: Thingy joins the user's tailnet to reach the MCP
//! servers on it. One `tailscaled` runs per signed-in user, without a network
//! device, and only its control socket leads onto the tailnet. Its SOCKS5 proxy
//! stays off: it has no password, so any process here could use it.

mod control;
mod process;
mod tunnel;

use crate::{
    apps::rayfish::{dir_of, ids_of},
    protocol::{TailscaleState, TailscaleStatus},
};
use control::{Backend, Status};
use futures::FutureExt;
use process::Home;
use std::{
    fmt, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use thingy_proto::owner::Owner;
use tokio::{
    sync::watch,
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;
use tunnel::Destination;
pub(crate) use tunnel::Tunnel;

/// Where the server image keeps `tailscaled`, and the user it runs as.
const BINARY: &str = "/usr/local/bin/tailscaled";
const RUN_AS: &str = "tailscale";
/// The users' folders, on the volume that survives a redeploy.
const ROOT: &str = "/data/tailscale";
/// How long Settings waits for the tailnet.
const STATE_WAIT: Duration = Duration::from_secs(2);
/// How long `tailscaled` may take to answer after its start.
const START_WAIT: Duration = Duration::from_secs(15);
/// How long a call waits for a `tailscaled` that is starting again.
const RESTART_WAIT: Duration = Duration::from_secs(10);
/// How long Tailscale may take to give the page to sign in on.
const PAGE_WAIT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(200);

/// Why Tailscale could not do something, worded for the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum TailscaleError {
    #[error("Tailscale is not part of this server. Use the Thingy server image to get it.")]
    Unavailable,
    #[error("Tailscale is starting. Try again in a moment.")]
    Starting,
    #[error("Sign in to Tailscale in Settings > Apps > Tailscale.")]
    SignedOut,
    #[error("An admin of your tailnet has to approve Thingy first.")]
    WaitingForApproval,
    #[error("{0} is not a machine on your tailnet. Settings > Apps > Tailscale lists them.")]
    NotOnTailnet(String),
    #[error(
        "{0} refused the connection. Check that the server runs there and listens on port {1}."
    )]
    Closed(String, u16),
    #[error(
        "{0} did not answer over Tailscale. Check that it is online, and that the access rules of \
         your tailnet let Thingy reach port {1}."
    )]
    NoAnswer(String, u16),
    #[error("Tailscale gave no page to sign in on. Try again in a moment.")]
    NoPage,
    #[error("Thingy could not remove its Tailscale keys. Try again in a moment.")]
    Kept,
    #[error("Tailscale stopped answering. Try again in a moment.")]
    Lost,
}

/// Where Tailscale is on this server.
#[derive(Clone, Debug)]
pub(crate) struct Install {
    pub(crate) binary: PathBuf,
    /// Holds a folder for each user.
    pub(crate) root: PathBuf,
    /// The user and group `tailscaled` runs as; `None` runs it as the server.
    pub(crate) run_as: Option<(u32, u32)>,
}

impl Install {
    /// The one the server image has; `None` anywhere else.
    pub(crate) fn find() -> Option<Self> {
        // Only root may start a process as another user.
        let root = fs::metadata("/proc/self").is_ok_and(|me| me.uid() == 0);
        let run_as = ids_of(&fs::read_to_string("/etc/passwd").ok()?, RUN_AS)?;

        (root && Path::new(BINARY).is_file()).then(|| Self {
            binary: BINARY.into(),
            root: ROOT.into(),
            run_as: Some(run_as),
        })
    }
}

/// One user's Tailscale.
pub(crate) struct Tailscale {
    /// `None` when this server has no Tailscale.
    home: Option<Home>,
    /// Whether `tailscaled` should run: the user signed in, or is doing so.
    wanted: watch::Sender<bool>,
    /// Whether it does.
    running: watch::Sender<bool>,
    /// Held while the user signs in or out.
    changing: Owner<()>,
    /// Ends once `run` returned and its process is gone.
    ended: CancellationToken,
}

impl fmt::Debug for Tailscale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tailscale")
            .field("dir", &self.home.as_ref().map(|home| &home.dir))
            .field("running", &*self.running.borrow())
            .finish()
    }
}

impl Tailscale {
    pub(crate) fn new(install: Option<Install>, user: &str) -> Arc<Self> {
        let home = install.and_then(|install| {
            let Some(dir) = dir_of(&install.root, user) else {
                log::warn!("tailscale: this user id cannot name a folder; user={user:?}");
                return None;
            };

            Home::new(install, dir)
                .inspect_err(|error| log::warn!("tailscale: unable to set up: {error:#}"))
                .ok()
        });
        // Signing out removes the folder, so one that is there is in use.
        let wanted = home.as_ref().is_some_and(|home| home.dir.exists());

        Arc::new(Self {
            home,
            wanted: watch::Sender::new(wanted),
            running: watch::Sender::new(false),
            changing: Owner::new(),
            ended: CancellationToken::new(),
        })
    }

    /// Keeps the user's `tailscaled` running while it is wanted, until `stopped`.
    pub(crate) async fn run(self: Arc<Self>, stopped: CancellationToken) {
        let _ended = self.ended.clone().drop_guard();

        if let Some(home) = &self.home {
            home.keep_running(&self.wanted, &self.running, &stopped)
                .await;
        }
    }

    /// Waits until `run` is over.
    pub(crate) async fn ended(&self) {
        self.ended.cancelled().await;
    }

    /// The user's tailnet as it is now. It answers soon, since Settings waits
    /// for it.
    pub(crate) async fn state(&self) -> TailscaleState {
        let bare = |status| TailscaleState {
            unavailable: None,
            status,
            sign_in_url: None,
            tailnet: None,
            address: None,
            machines: Vec::new(),
        };

        match timeout(STATE_WAIT, self.status()).await {
            Ok(Ok(status)) => status.into_state(),
            Ok(Err(TailscaleError::SignedOut)) => bare(TailscaleStatus::SignedOut),
            Ok(Err(TailscaleError::Unavailable)) => TailscaleState {
                unavailable: Some(TailscaleError::Unavailable.to_string()),
                ..bare(TailscaleStatus::SignedOut)
            },
            Ok(Err(_)) | Err(_) => bare(TailscaleStatus::Connecting),
        }
    }

    /// Starts a sign-in, which the user finishes in the browser. One under way
    /// goes on, and a finished one stays.
    pub(crate) async fn sign_in(self: &Arc<Self>) -> Result<(), TailscaleError> {
        let this = self.clone();
        self.changing
            .run(move |()| async move { this.begin_sign_in().await }.boxed())
            .await
    }

    async fn begin_sign_in(&self) -> Result<(), TailscaleError> {
        let home = self.home.as_ref().ok_or(TailscaleError::Unavailable)?;
        self.wanted.send_replace(true);

        let status = self
            .status_when(START_WAIT, |_| true)
            .await
            .ok_or(TailscaleError::Starting)?;

        if status.backend != Backend::NeedsLogin || !status.auth_url.is_empty() {
            return Ok(());
        }

        home.control.start_sign_in().await?;
        self.status_when(PAGE_WAIT, |status| {
            status.backend != Backend::NeedsLogin || !status.auth_url.is_empty()
        })
        .await
        .map(drop)
        .ok_or(TailscaleError::NoPage)
    }

    /// Takes Thingy off the tailnet and forgets its keys.
    pub(crate) async fn sign_out(self: &Arc<Self>) -> Result<(), TailscaleError> {
        let this = self.clone();
        self.changing
            .run(move |()| async move { this.leave().await }.boxed())
            .await
    }

    async fn leave(&self) -> Result<(), TailscaleError> {
        let home = self.home.as_ref().ok_or(TailscaleError::Unavailable)?;

        if *self.running.borrow()
            && let Err(error) = home.control.sign_out().await
        {
            // Without its keys the machine left on the tailnet can do nothing.
            log::warn!("tailscale: unable to leave the tailnet: {error}");
        }

        self.wanted.send_replace(false);
        // It never closes while `self` holds the sender.
        let _ = self.running.subscribe().wait_for(|running| !running).await;

        match tokio::fs::remove_dir_all(&home.dir).await {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => {
                log::warn!("tailscale: unable to remove the keys: {error}");
                Err(TailscaleError::Kept)
            }
        }
    }

    /// A way to the machine and port of `url`, when it is on the tailnet.
    pub(crate) async fn tunnel(&self, url: &str) -> Result<Tunnel, TailscaleError> {
        let home = self.home.as_ref().ok_or(TailscaleError::Unavailable)?;
        let to = Destination::of(url)?;
        self.connected().await?.machine(&to)?;

        Tunnel::open(home, to).map_err(|error| {
            log::warn!("tailscale: unable to open a tunnel: {error}");
            TailscaleError::Lost
        })
    }

    /// Why nothing answered at `url`.
    pub(crate) async fn no_answer(&self, url: &str) -> TailscaleError {
        let tried = async {
            let home = self.home.as_ref().ok_or(TailscaleError::Unavailable)?;
            let to = Destination::of(url)?;
            home.control.connect(&to).await?;
            Ok(to)
        };

        match tried.await {
            Ok(Destination { host, port }) => TailscaleError::NoAnswer(host.to_string(), port),
            Err(error) => error,
        }
    }

    /// The status once Thingy is on the tailnet, waiting a little for a
    /// `tailscaled` that is starting.
    async fn connected(&self) -> Result<Status, TailscaleError> {
        let settled =
            |status: &Status| !matches!(status.backend, Backend::Starting | Backend::Other);
        let status = match self.status().await {
            Ok(status) if settled(&status) => status,
            Ok(_) | Err(TailscaleError::Starting) => self
                .status_when(RESTART_WAIT, settled)
                .await
                .ok_or(TailscaleError::Starting)?,
            Err(error) => return Err(error),
        };

        match status.backend {
            Backend::Running => Ok(status),
            Backend::NeedsLogin => Err(TailscaleError::SignedOut),
            Backend::NeedsMachineAuth => Err(TailscaleError::WaitingForApproval),
            Backend::Starting | Backend::Other => Err(TailscaleError::Starting),
        }
    }

    async fn status(&self) -> Result<Status, TailscaleError> {
        let home = self.home.as_ref().ok_or(TailscaleError::Unavailable)?;

        if !*self.wanted.borrow() {
            return Err(TailscaleError::SignedOut);
        }

        home.control.status().await
    }

    /// The first status that is `enough`, asked for until `limit` passed.
    async fn status_when(
        &self,
        limit: Duration,
        enough: impl Fn(&Status) -> bool,
    ) -> Option<Status> {
        let asked = async {
            loop {
                if let Ok(status) = self.status().await
                    && enough(&status)
                {
                    return status;
                }

                sleep(POLL).await;
            }
        };
        timeout(limit, asked).await.ok()
    }
}

#[cfg(test)]
#[path = "../../tests/apps_tailscale.rs"]
mod tests;
