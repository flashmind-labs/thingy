//! The `thingy-server` process: started on its config, its output kept for
//! Settings, and stopped the way the server stops cleanly, on SIGINT.

use super::{bundle::Bundle, files::LocalFiles};
use anyhow::{Context, Result};
use std::{
    collections::VecDeque,
    fs,
    future::Future,
    path::Path,
    process::{ExitStatus, Stdio},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    process::Command,
    sync::watch,
    time::timeout,
};

/// Lines of output kept, the newest last.
const KEPT_LINES: usize = 200;
/// How long a stopping server may take before it is killed: a little over
/// the drain the config gives it.
const STOP_WAIT: Duration = Duration::from_secs(15);
/// The server's logging: what Settings and the log files need, without
/// iroh's networking chatter.
const LOG_FILTER: &str = "info,html5ever=warn,iroh=warn,noq=warn,n0=warn,netwatch=warn,netdev=warn,portmapper=warn,igd_next=warn";
/// What the inherited environment must not set for it: the config says all.
const CLEARED: [&str; 3] = ["DATABASE_URL", "THINGY_SECRET_KEY", "THINGY_INSTANCE"];

/// The server's last lines of output.
#[derive(Clone, Default)]
pub(super) struct Output(Arc<Mutex<VecDeque<String>>>);

impl Output {
    fn push(&self, line: String) {
        let mut lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);

        if lines.len() == KEPT_LINES {
            lines.pop_front();
        }

        lines.push_back(line);
    }

    /// The last `count` lines.
    pub fn tail(&self, count: usize) -> Vec<String> {
        let lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        lines
            .iter()
            .skip(lines.len().saturating_sub(count))
            .cloned()
            .collect()
    }
}

/// A started server.
pub(super) struct ServerProcess {
    pid: u32,
    /// None while it runs, then how it ended.
    exited: watch::Receiver<Option<ExitStatus>>,
    pub output: Output,
}

impl ServerProcess {
    /// Starts the server on `config`, in its own folder. One left running
    /// by an app that did not quit cleanly is stopped first.
    pub async fn spawn(bundle: &Bundle, files: &LocalFiles, config: &Path) -> Result<Self> {
        stop_left(&files.server_pid()).await;
        // Named from its folder: the server puts its admin socket beside it,
        // and a socket's full path in the data folder is too long for macOS.
        let config = config.file_name().context("the config has no file name")?;
        let mut command = Command::new(&bundle.server);
        command
            .arg(config)
            .current_dir(files.server_dir())
            .env("RUST_LOG", LOG_FILTER)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        for name in CLEARED {
            command.env_remove(name);
        }

        let mut child = command.spawn().context("starting the local server")?;
        let pid = child.id().context("the local server ended at once")?;
        let output = Output::default();

        if let Some(out) = child.stdout.take() {
            tokio::spawn(keep(out, output.clone()));
        }

        if let Some(err) = child.stderr.take() {
            tokio::spawn(keep(err, output.clone()));
        }

        if let Err(e) = fs::write(files.server_pid(), pid.to_string()) {
            log::warn!("saving the local server's pid: {e}");
        }

        let (ended, exited) = watch::channel(None);
        tokio::spawn(async move {
            let status = child.wait().await;
            let _ = ended.send(Some(status.unwrap_or_else(|_| failed_status())));
        });
        Ok(Self {
            pid,
            exited,
            output,
        })
    }

    /// Waits until the server ends, with how it ended.
    pub async fn ended(&self) -> ExitStatus {
        wait_exit(self.exited.clone()).await
    }

    /// `ended`, for a task that outlives this.
    pub fn clone_exit(&self) -> impl Future<Output = ExitStatus> + Send + 'static {
        wait_exit(self.exited.clone())
    }

    /// Asks the server to stop, and kills it when it takes too long.
    pub async fn stop(&self, files: &LocalFiles) {
        signal(self.pid, Signal::Interrupt);

        if timeout(STOP_WAIT, self.ended()).await.is_err() {
            log::warn!("the local server did not stop in time; killing it");
            signal(self.pid, Signal::Kill);
            let _ = timeout(STOP_WAIT, self.ended()).await;
        }

        let _ = fs::remove_file(files.server_pid());
    }
}

async fn wait_exit(mut exited: watch::Receiver<Option<ExitStatus>>) -> ExitStatus {
    match exited.wait_for(Option::is_some).await {
        Ok(status) => status.unwrap_or_else(failed_status),
        Err(_) => failed_status(),
    }
}

/// Keeps each line `stream` writes.
async fn keep(stream: impl AsyncRead + Unpin, output: Output) {
    let mut lines = BufReader::new(stream).lines();

    while let Ok(Some(line)) = lines.next_line().await {
        output.push(line);
    }
}

/// Stops a server an earlier run of the app left behind, when the pid it
/// saved is still a `thingy-server`.
async fn stop_left(pid_file: &Path) {
    let Some(pid) = fs::read_to_string(pid_file)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
    else {
        return;
    };

    let _ = fs::remove_file(pid_file);

    if !is_server(pid) {
        return;
    }

    log::info!("stopping the local server left running");
    signal(pid, Signal::Interrupt);

    for _ in 0..STOP_WAIT.as_secs() * 4 {
        if !is_server(pid) {
            return;
        }

        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    signal(pid, Signal::Kill);
}

/// Whether the process `pid` runs `thingy-server`.
fn is_server(pid: u32) -> bool {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

    let pid = Pid::from_u32(pid);
    let Ok(mut system) = System::new() else {
        return false;
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    system.process(pid).is_some_and(|process| {
        process
            .name()
            .to_string_lossy()
            .starts_with("thingy-server")
    })
}

#[derive(Clone, Copy)]
enum Signal {
    Interrupt,
    Kill,
}

#[cfg(unix)]
fn signal(pid: u32, signal: Signal) {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return;
    };
    let signal = match signal {
        Signal::Interrupt => libc::SIGINT,
        Signal::Kill => libc::SIGKILL,
    };
    // SAFETY: kill only sends a signal; a pid that is gone gets an error.
    unsafe {
        libc::kill(pid, signal);
    }
}

#[cfg(not(unix))]
fn signal(_pid: u32, _signal: Signal) {}

/// How a server ended that could not be waited for.
fn failed_status() -> ExitStatus {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        ExitStatus::from_raw(1 << 8)
    }
    #[cfg(not(unix))]
    {
        use std::os::windows::process::ExitStatusExt;
        ExitStatus::from_raw(1)
    }
}
