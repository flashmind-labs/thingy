//! Keeps `cloudflared` running for the published address.

use crate::apps::rayfish::ids_of;
use secrecy::{ExposeSecret, SecretString};
use std::{
    env, fs, io, os::unix::fs::MetadataExt, path::PathBuf, process::Stdio, sync::Mutex,
    time::Duration,
};
use tokio::{
    process::{Child, Command},
    task::JoinHandle,
    time::{Instant, sleep},
};
use tokio_util::sync::CancellationToken;

const PROGRAM: &str = "cloudflared";
/// The user the server image runs it as.
const RUN_AS: &str = "cloudflared";
/// The wait before the first restart; it doubles up to `MAX_DELAY`.
const FIRST_DELAY: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(60);
/// A process that ran this long starts the delays over.
const STEADY: Duration = Duration::from_secs(60);

/// Where `cloudflared` is on this server.
#[derive(Clone, Debug)]
pub(crate) struct Install {
    pub(crate) binary: PathBuf,
    /// The user and group it runs as; `None` runs it as the server.
    pub(crate) run_as: Option<(u32, u32)>,
}

impl Install {
    /// The one on `PATH`, under a user of its own where the server may do that.
    pub(crate) fn find() -> Option<Self> {
        let binary = env::split_paths(&env::var_os("PATH")?)
            .map(|dir| dir.join(PROGRAM))
            .find(|path| path.is_file())?;
        let root = fs::metadata("/proc/self").is_ok_and(|me| me.uid() == 0);
        let run_as = root
            .then(|| fs::read_to_string("/etc/passwd").ok())
            .flatten()
            .and_then(|passwd| ids_of(&passwd, RUN_AS));
        Some(Self { binary, run_as })
    }

    fn spawn(&self, token: &SecretString) -> io::Result<Child> {
        let mut command = Command::new(&self.binary);
        // The token goes in by environment: every user can read arguments.
        command
            .args(["tunnel", "--no-autoupdate", "--metrics", "127.0.0.1:0"])
            .args(["--management-diagnostics=false", "run"])
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("TUNNEL_TOKEN", token.expose_secret())
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        if let Some((uid, gid)) = self.run_as {
            command.uid(uid).gid(gid);
        }

        command.spawn()
    }
}

struct Running {
    stop: CancellationToken,
    task: JoinHandle<()>,
    since: Instant,
}

/// Runs one tunnel at a time.
pub(crate) struct Runner {
    install: Option<Install>,
    running: Mutex<Option<Running>>,
}

impl Runner {
    pub(crate) fn new(install: Option<Install>) -> Self {
        Self {
            install,
            running: Mutex::default(),
        }
    }

    pub(crate) fn installed(&self) -> bool {
        self.install.is_some()
    }

    /// How long the tunnel has been kept running; `None` while there is none.
    pub(crate) fn age(&self) -> Option<Duration> {
        crate::lock(&self.running)
            .as_ref()
            .map(|running| running.since.elapsed())
    }

    /// Runs the tunnel `token` belongs to until `stop`.
    pub(crate) async fn start(&self, token: SecretString) {
        self.stop().await;

        let Some(install) = self.install.clone() else {
            return;
        };
        let stop = CancellationToken::new();
        let task = tokio::spawn(keep_running(install, token, stop.clone()));
        *crate::lock(&self.running) = Some(Running {
            stop,
            task,
            since: Instant::now(),
        });
    }

    /// Ends the process, and returns once it is gone.
    pub(crate) async fn stop(&self) {
        let running = crate::lock(&self.running).take();

        if let Some(Running { stop, task, .. }) = running {
            stop.cancel();

            if let Err(error) = task.await {
                log::warn!("cloudflare: the tunnel's task ended badly: {error}");
            }
        }
    }
}

/// Starts `cloudflared` again each time it exits, until `stopped`.
async fn keep_running(install: Install, token: SecretString, stopped: CancellationToken) {
    let mut delay = FIRST_DELAY;

    loop {
        let started = Instant::now();

        match install.spawn(&token) {
            Ok(mut child) => tokio::select! {
                () = stopped.cancelled() => {
                    if let Err(error) = child.kill().await {
                        log::debug!("cloudflare: killing cloudflared: {error}");
                    }

                    return;
                }
                _ = child.wait() => {
                    log::warn!("cloudflare: cloudflared exited, starting it again in {delay:?}");
                }
            },
            Err(error) => log::warn!(
                "cloudflare: cloudflared did not start, trying again in {delay:?}: {error}"
            ),
        }

        if started.elapsed() >= STEADY {
            delay = FIRST_DELAY;
        }

        tokio::select! {
            () = stopped.cancelled() => return,
            () = sleep(delay) => {}
        }

        delay = (delay * 2).min(MAX_DELAY);
    }
}

#[cfg(test)]
#[path = "../../tests/apps_cloudflare_process.rs"]
pub(crate) mod tests;
