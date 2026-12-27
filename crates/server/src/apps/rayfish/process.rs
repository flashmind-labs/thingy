//! Keeps one user's `ray rootless` running and says where its proxy listens.

use super::{ANSWER_WAIT, Install, control};
use anyhow::{Context, Result};
use ray_proto::{GlobalKey, NodeKey, ipc::IpcMessage};
use secrecy::{ExposeSecret, SecretString};
use std::{
    fs::{DirBuilder, Permissions},
    io,
    os::unix::fs::{DirBuilderExt, PermissionsExt, chown},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, ChildStdout, Command},
    sync::{oneshot, watch},
    time::{Instant, sleep, timeout},
};
use tokio_util::sync::CancellationToken;

/// What `ray rootless` prints before the address of its SOCKS5 proxy.
const ADDRESS: &str = "SOCKS5 proxy: socks5h://";
/// How long a new process may take to listen.
const START_WAIT: Duration = Duration::from_secs(30);
/// The wait before the first restart; it doubles up to `MAX_DELAY`.
const FIRST_DELAY: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(60);
/// A process that ran this long starts the delays over.
const STEADY: Duration = Duration::from_secs(60);
/// How long a process may take to end by itself.
const STOP_WAIT: Duration = Duration::from_secs(5);

/// The proxy of the process running now.
#[derive(Clone)]
pub(crate) struct Running {
    /// Where it listens, such as `127.0.0.1:40000`.
    pub(crate) address: String,
    password: SecretString,
}

impl Running {
    /// The proxy's URL, with its password.
    pub(crate) fn url(&self) -> SecretString {
        SecretString::from(format!(
            "socks5h://ray:{}@{}",
            self.password.expose_secret(),
            self.address
        ))
    }
}

/// One user's folder, and the `ray` that keeps its state there.
pub(super) struct Home {
    pub(super) install: Install,
    pub(super) dir: PathBuf,
}

impl Home {
    pub(super) fn socket(&self) -> PathBuf {
        self.dir.join("run/rayfish.sock")
    }

    /// Runs `ray` until `stopped`, starting it again when it exits.
    pub(super) async fn keep_running(
        &self,
        running: &watch::Sender<Option<Running>>,
        stopped: &CancellationToken,
    ) {
        let mut delay = FIRST_DELAY;

        while !stopped.is_cancelled() {
            let started = Instant::now();
            let ended = self.run_once(running, stopped).await;
            running.send_replace(None);

            if stopped.is_cancelled() {
                return;
            }

            if started.elapsed() >= STEADY {
                delay = FIRST_DELAY;
            }

            match ended {
                Ok(()) => log::warn!("rayfish: ray exited, starting it again in {delay:?}"),
                Err(error) => {
                    log::warn!("rayfish: ray did not start, trying again in {delay:?}: {error:#}")
                }
            }

            tokio::select! {
                () = stopped.cancelled() => {}
                () = sleep(delay) => {}
            }

            delay = (delay * 2).min(MAX_DELAY);
        }
    }

    /// Starts `ray`, tells `running` where its proxy is, and waits for its end.
    async fn run_once(
        &self,
        running: &watch::Sender<Option<Running>>,
        stopped: &CancellationToken,
    ) -> Result<()> {
        self.make_dir().context("making its folder")?;
        let mut child = self.spawn().context("starting it")?;
        let stdout = child.stdout.take().context("no output to read")?;

        tokio::select! {
            () = stopped.cancelled() => {}
            ready = self.ready(stdout) => match ready {
                Ok(ready) => {
                    running.send_replace(Some(ready));

                    tokio::select! {
                        () = stopped.cancelled() => {}
                        ended = child.wait() => return ended.map(drop).context("waiting for it"),
                    }
                }
                Err(error) => {
                    stop(&mut child).await;
                    return Err(error);
                }
            },
        }

        running.send_replace(None);
        stop(&mut child).await;
        Ok(())
    }

    /// The folder only its owner reads, since it holds the network keys.
    fn make_dir(&self) -> io::Result<()> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        std::fs::set_permissions(&self.dir, Permissions::from_mode(0o700))?;

        if let Some((uid, gid)) = self.install.run_as {
            chown(&self.dir, Some(uid), Some(gid))?;
        }

        Ok(())
    }

    fn spawn(&self) -> io::Result<Child> {
        let mut command = Command::new(&self.install.binary);
        // The proxy alone: no port of this server is exposed to the networks.
        command
            .args(["rootless", "--socks5", "127.0.0.1:0"])
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", &self.dir)
            .env("RAYFISH_ROOTLESS_DIR", &self.dir)
            .current_dir(&self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        if let Some((uid, gid)) = self.install.run_as {
            command.uid(uid).gid(gid);
        }

        command.spawn()
    }

    /// Waits until the process listens, and sets it up.
    async fn ready(&self, stdout: ChildStdout) -> Result<Running> {
        let (tell, address) = oneshot::channel();
        tokio::spawn(read_output(stdout, tell));
        let address = timeout(START_WAIT, address)
            .await
            .context("it did not say where it listens")?
            .context("it ended before it listened")?;
        let password = tokio::fs::read_to_string(self.dir.join("proxy-password"))
            .await
            .context("reading its proxy password")?;

        // Otherwise it announces Thingy to every machine on the local network.
        let quiet = IpcMessage::ConfigSet {
            key: NodeKey::Global(GlobalKey::Mdns),
            value: "off".to_owned(),
            replace: false,
        };

        if let Err(error) = control::ask(&self.socket(), quiet, ANSWER_WAIT).await {
            log::warn!("rayfish: unable to turn local discovery off: {error}");
        }

        Ok(Running {
            address,
            password: SecretString::from(password.trim().to_owned()),
        })
    }
}

/// Reads all the process prints, so it never waits on a full pipe, and tells
/// the address it gives. Nothing is logged: it names networks and peers.
async fn read_output(stdout: ChildStdout, tell: oneshot::Sender<String>) {
    let mut tell = Some(tell);
    let mut lines = BufReader::new(stdout);
    let mut line = Vec::new();

    while lines
        .read_until(b'\n', &mut line)
        .await
        .is_ok_and(|n| n > 0)
    {
        if tell.is_some()
            && let Some(address) = String::from_utf8_lossy(&line).trim().strip_prefix(ADDRESS)
            && let Some(tell) = tell.take()
        {
            let _ = tell.send(address.to_owned());
        }

        line.clear();
    }
}

/// Asks the process to end, and kills it when it does not.
pub(crate) async fn stop(child: &mut Child) {
    if let Some(pid) = child.id() {
        let asked = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .await;

        if asked.is_ok_and(|status| status.success())
            && timeout(STOP_WAIT, child.wait()).await.is_ok()
        {
            return;
        }
    }

    if let Err(error) = child.kill().await {
        log::debug!("unable to kill a process that did not end: {error}");
    }
}

/// Whether `user` may name a folder.
pub(crate) fn dir_of(root: &Path, user: &str) -> Option<PathBuf> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    (!user.is_empty() && user.bytes().all(plain)).then(|| root.join(user))
}
