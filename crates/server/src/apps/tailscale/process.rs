//! Keeps one user's `tailscaled` running while the user is signed in.

use super::{Install, control::Control};
use crate::apps::rayfish::stop;
use anyhow::{Context, Result};
use std::{
    fs::{self, DirBuilder, Permissions},
    io,
    os::unix::fs::{DirBuilderExt, PermissionsExt, chown},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    process::{Child, Command},
    sync::watch,
    time::{Instant, sleep},
};
use tokio_util::sync::CancellationToken;

/// The wait before the first restart; it doubles up to `MAX_DELAY`.
const FIRST_DELAY: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(60);
/// A process that ran this long starts the delays over.
const STEADY: Duration = Duration::from_secs(60);

/// One user's folder, and the `tailscaled` that keeps its keys there.
pub(super) struct Home {
    install: Install,
    pub(super) dir: PathBuf,
    pub(super) control: Control,
}

impl Home {
    pub(super) fn new(install: Install, dir: PathBuf) -> Result<Self> {
        let control = Control::new(&socket(&dir)).context("building the control client")?;
        let home = Self {
            install,
            dir,
            control,
        };

        // Those of a server that did not end cleanly.
        match fs::remove_dir_all(home.tunnels_dir()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(error).context("removing old tunnels")
            }
            _ => Ok(home),
        }
    }

    fn tunnels_dir(&self) -> PathBuf {
        self.dir.join("via")
    }

    /// The folder of the open tunnels' sockets.
    pub(super) fn tunnels(&self) -> io::Result<PathBuf> {
        let dir = self.tunnels_dir();

        match DirBuilder::new().mode(0o700).create(&dir) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
            _ => Ok(dir),
        }
    }

    /// Runs `tailscaled` while `wanted`, starting it again when it exits, until
    /// `stopped`.
    pub(super) async fn keep_running(
        &self,
        wanted: &watch::Sender<bool>,
        running: &watch::Sender<bool>,
        stopped: &CancellationToken,
    ) {
        let mut wanted = wanted.subscribe();
        let mut delay = FIRST_DELAY;

        loop {
            tokio::select! {
                () = stopped.cancelled() => return,
                asked = wanted.wait_for(|wanted| *wanted) => if asked.is_err() { return },
            }

            let started = Instant::now();
            running.send_replace(true);
            let ended = self.run_once(&mut wanted, stopped).await;
            running.send_replace(false);

            if stopped.is_cancelled() {
                return;
            }

            if !*wanted.borrow() || started.elapsed() >= STEADY {
                delay = FIRST_DELAY;
            }

            match ended {
                Ok(Ended::Asked) => continue,
                Ok(Ended::Alone) => {
                    log::warn!("tailscale: tailscaled exited, starting it again in {delay:?}")
                }
                Err(error) => log::warn!(
                    "tailscale: tailscaled did not start, trying again in {delay:?}: {error:#}"
                ),
            }

            tokio::select! {
                () = stopped.cancelled() => return,
                () = sleep(delay) => {}
            }

            delay = (delay * 2).min(MAX_DELAY);
        }
    }

    async fn run_once(
        &self,
        wanted: &mut watch::Receiver<bool>,
        stopped: &CancellationToken,
    ) -> Result<Ended> {
        self.make_dir().context("making its folder")?;
        let mut child = self.spawn().context("starting it")?;

        tokio::select! {
            () = stopped.cancelled() => {}
            _ = wanted.wait_for(|wanted| !*wanted) => {}
            ended = child.wait() => {
                ended.context("waiting for it")?;
                return Ok(Ended::Alone);
            }
        }

        stop(&mut child).await;
        Ok(Ended::Asked)
    }

    /// The folder only its owner enters. It holds the keys, and `tailscaled`
    /// lets every user write to the socket in it.
    fn make_dir(&self) -> io::Result<()> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        fs::set_permissions(&self.dir, Permissions::from_mode(0o700))?;

        if let Some((uid, gid)) = self.install.run_as {
            chown(&self.dir, Some(uid), Some(gid))?;
        }

        Ok(())
    }

    fn spawn(&self) -> io::Result<Child> {
        let mut command = Command::new(&self.install.binary);
        // Without a network device it needs no rights, and no port listens here.
        command
            .args(["--tun=userspace-networking", "--port=0"])
            .arg("--statedir")
            .arg(&self.dir)
            .arg("--socket")
            .arg(socket(&self.dir))
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", &self.dir)
            // Otherwise it sends its log, which names machines, to Tailscale.
            .env("TS_NO_LOGS_NO_SUPPORT", "true")
            .current_dir(&self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        if let Some((uid, gid)) = self.install.run_as {
            command.uid(uid).gid(gid);
        }

        command.spawn()
    }
}

/// Why a `tailscaled` is over.
enum Ended {
    /// A sign-out or a shutdown ended it.
    Asked,
    Alone,
}

fn socket(dir: &Path) -> PathBuf {
    dir.join("tailscaled.sock")
}
