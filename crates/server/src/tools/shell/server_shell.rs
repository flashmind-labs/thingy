//! A shell command on Thingy's own Linux server, for `run_command` on the
//! server: it runs with `bash -lc` inside the server's container, as root.
//!
//! It runs without asking: the user chose that, as on the Mac. The
//! command gets a small environment of its own, never the server's, so the
//! server's settings are not handed to it by default. That keeps them out of
//! casual reach only: a root command can read anything in the container.
//!
//! The command runs in a process group of its own. Running out of time or a
//! stopped turn kills that group; a normal end leaves it alone, so whatever
//! the command started in the background keeps running.

use crate::protocol::desktop::{COMMAND_TIMEOUT_MAX_SECS, CommandRun};
use std::{
    io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use thingy_terminal::Lifeline;
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::{Child, Command},
    task::JoinHandle,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

/// Where commands run unless the call says otherwise. It lives on the data
/// volume, the one place that survives a redeploy; the entrypoint makes it.
pub(crate) const WORKSPACE: &str = "/data/workspace";
/// Where `npm install -g` puts packages, so they survive a redeploy too.
const NPM_PREFIX: &str = "/data/workspace/.npm-global";
/// Where uv keeps its tools, Pythons and cache, so `uvx` installs survive a redeploy.
const UV_HOME: &str = "/data/workspace/.uv";
/// Where Bun keeps its global installs and cache, for the same reason.
const BUN_HOME: &str = "/data/workspace/.bun";
/// The home folder commands see.
const HOME: &str = "/root";
/// The shell: a login bash, so `/etc/profile.d` puts the npm prefix on PATH.
const SHELL: [&str; 2] = ["/bin/bash", "-lc"];
/// What the shell runs: change to the folder, then the command, both given
/// as arguments rather than in the environment.
const SCRIPT: &str = r#"cd -- "$1" || exit 1; command=$2; shift 2; eval "$command""#;
/// The most of each stream the model reads, from its end.
const MAX_OUTPUT: usize = 6000;
/// How long the output may stay open after the command ended, held by
/// something it left running in the background.
const OUTPUT_GRACE: Duration = Duration::from_secs(2);
/// How long a killed command may take to be reaped.
const KILL_WAIT: Duration = Duration::from_secs(5);
/// How long a command's pipe may stay open after it ended before something
/// it started counts as still running.
const END_GRACE: Duration = Duration::from_millis(200);

/// Whether this server can run commands: only inside its container, where
/// the entrypoint made the workspace.
pub(crate) fn available() -> bool {
    Path::new(WORKSPACE).is_dir()
}

/// Where `agent-browser` keeps the state of its sessions.
pub(crate) fn browser_state() -> PathBuf {
    Path::new(HOME).join(".agent-browser")
}

/// The whole environment a command gets. Nothing of the server's own is
/// passed on.
pub(crate) fn command_env() -> Vec<(&'static str, String)> {
    vec![
        (
            "PATH",
            format!(
                "{NPM_PREFIX}/bin:{UV_HOME}/bin:{BUN_HOME}/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
            ),
        ),
        ("HOME", HOME.to_owned()),
        ("USER", "root".to_owned()),
        ("LOGNAME", "root".to_owned()),
        ("LANG", "C.UTF-8".to_owned()),
        ("TERM", "dumb".to_owned()),
        ("NO_COLOR", "1".to_owned()),
        ("DEBIAN_FRONTEND", "noninteractive".to_owned()),
        ("NPM_CONFIG_PREFIX", NPM_PREFIX.to_owned()),
        ("UV_TOOL_DIR", format!("{UV_HOME}/tools")),
        ("UV_TOOL_BIN_DIR", format!("{UV_HOME}/bin")),
        ("UV_PYTHON_INSTALL_DIR", format!("{UV_HOME}/python")),
        ("UV_CACHE_DIR", format!("{UV_HOME}/cache")),
        ("BUN_INSTALL", BUN_HOME.to_owned()),
    ]
}

/// Why `command` may not run `agent-browser`: the assistant uses its browser tools instead.
pub(crate) fn refuses_agent_browser(command: &str) -> Option<&'static str> {
    let flat: String = command
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '"' | '\'' | '\\'))
        .collect();

    flat.split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .any(|word| word == "agent-browser")
        .then_some("Not run: use the browser_ or chrome_ tools instead of agent-browser.")
}

/// Where a command runs: the workspace, a folder in it for a relative
/// `cwd`, or the home folder for a leading `~`. The shell checks it exists.
pub(crate) fn folder(cwd: Option<&Path>) -> PathBuf {
    let Some(cwd) = cwd else {
        return PathBuf::from(WORKSPACE);
    };

    match cwd.strip_prefix("~") {
        Ok(rest) => Path::new(HOME).join(rest),
        Err(_) => Path::new(WORKSPACE).join(cwd),
    }
}

/// How a command ended, short of finishing.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stopped {
    /// The turn was stopped, and the command with it.
    Cancelled,
    /// It could not start or be waited for.
    Failed(String),
}

/// How readily Linux's OOM killer sacrifices a child process before
/// `thingy-server` (`oom_score_adj = 0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OomScore {
    /// Disposable shell commands, interactive sessions, and browser helpers (`+800`).
    Tool,
    /// Long-lived custom MCP child servers (`+400`).
    Mcp,
}

impl OomScore {
    #[cfg(target_os = "linux")]
    const fn bytes(self) -> &'static [u8] {
        match self {
            Self::Tool => b"800\n",
            Self::Mcp => b"400\n",
        }
    }
}

/// Raises `oom_score_adj` on `command` before `exec` so Linux's OOM killer
/// terminates a runaway child process instead of `thingy-server`.
#[cfg(target_os = "linux")]
pub(crate) fn prefer_oom_kill_child(command: &mut Command, score: OomScore) {
    let bytes = score.bytes();

    // SAFETY: Runs in the forked child before `exec` and calls only
    // async-signal-safe syscalls with static inputs and no heap allocation.
    unsafe {
        command.pre_exec(move || {
            write_oom_score_adj(bytes);
            Ok(())
        });
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn prefer_oom_kill_child(_command: &mut Command, _score: OomScore) {}

/// Runs `command` in `cwd` (see [`folder`]) for at most `timeout_secs`, until
/// `cancel` fires, with `env` added to [`command_env`].
pub(crate) async fn run(
    command: &str,
    cwd: Option<&Path>,
    timeout_secs: u64,
    env: &[(String, String)],
    cancel: &CancellationToken,
) -> Result<(CommandRun, Option<Lifeline>), Stopped> {
    run_with(&SHELL, command, cwd, timeout_secs, env, cancel).await
}

/// Runs `command` with `shell`, which takes [`SCRIPT`] and its arguments.
async fn run_with(
    shell: &[&str],
    command: &str,
    cwd: Option<&Path>,
    timeout_secs: u64,
    env: &[(String, String)],
    cancel: &CancellationToken,
) -> Result<(CommandRun, Option<Lifeline>), Stopped> {
    let Some((program, args)) = shell.split_first() else {
        return Err(Stopped::Failed(
            "No shell to run the command with.".to_owned(),
        ));
    };
    let limit = Duration::from_secs(timeout_secs.clamp(1, COMMAND_TIMEOUT_MAX_SECS));

    let mut process = shell_command(program, args, command, cwd);
    process
        .envs(env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let lifeline = Lifeline::attach(&mut process);

    let mut child = process
        .spawn()
        .map_err(|e| Stopped::Failed(format!("The command could not start: {e}")))?;
    // It holds the pipe's write end.
    drop(process);
    // Stops the group if this future is dropped before the command ends.
    let mut guard = GroupGuard(child.id());
    let stdout = child.stdout.take().map(keep_tail);
    let stderr = child.stderr.take().map(keep_tail);

    let ended = tokio::select! {
        status = child.wait() => Ended::Exited(status),
        _ = tokio::time::sleep(limit) => Ended::TimedOut,
        _ = cancel.cancelled() => Ended::Cancelled,
    };
    guard.0 = None;

    let (status, timed_out) = match ended {
        Ended::Exited(status) => (Some(status), false),
        Ended::TimedOut => (stop(&mut child).await, true),
        Ended::Cancelled => {
            stop(&mut child).await;
            return Err(Stopped::Cancelled);
        }
    };
    let (exit_code, killed_by_sigkill) = match status {
        Some(Ok(status)) => {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                let sig = status.signal();
                let code = status.code().or_else(|| sig.map(|s| 128 + s));
                (code, sig == Some(9) || code == Some(137))
            }
            #[cfg(not(unix))]
            {
                (status.code(), status.code() == Some(137))
            }
        }
        Some(Err(e)) => {
            return Err(Stopped::Failed(format!(
                "The command could not be waited for: {e}"
            )));
        }
        None => (None, false),
    };
    let stdout = collect(stdout).await;
    let mut stderr = collect(stderr).await;

    if !timed_out && killed_by_sigkill && !stderr.to_ascii_lowercase().contains("out of memory") {
        if !stderr.is_empty() {
            stderr.push('\n');
        }

        stderr.push_str("Process killed by signal 9 (SIGKILL, likely out of memory).");
    }

    let run = CommandRun {
        exit_code,
        stdout,
        stderr,
        timed_out,
        watch: None,
    };

    Ok((run, still_running(lifeline).await))
}

/// `lifeline`, when something still holds it after [`END_GRACE`].
pub(crate) async fn still_running(lifeline: io::Result<Lifeline>) -> Option<Lifeline> {
    let mut lifeline = lifeline
        .inspect_err(|e| log::warn!("a command cannot be watched: {e}"))
        .ok()?;

    match timeout(END_GRACE, lifeline.released()).await {
        Ok(()) => None,
        Err(_) => Some(lifeline),
    }
}

/// `program` with `args` running [`SCRIPT`] for `command` in `cwd`, with
/// [`command_env`] and nothing else: no stdio set, for a pipe or a terminal.
fn shell_command(program: &str, args: &[&str], command: &str, cwd: Option<&Path>) -> Command {
    let mut process = Command::new(program);
    prefer_oom_kill_child(&mut process, OomScore::Tool);
    process
        .args(args)
        .arg(SCRIPT)
        .arg("bash")
        .arg(folder(cwd))
        .arg(command)
        .env_clear()
        .envs(command_env());
    process
}

#[cfg(target_os = "linux")]
fn write_oom_score_adj(bytes: &'static [u8]) {
    const PATH: &std::ffi::CStr = c"/proc/self/oom_score_adj";

    // SAFETY: Raw async-signal-safe syscalls on a NUL-terminated static path
    // and a static byte slice. When `Command::uid` drops privileges before
    // `pre_exec`, Linux clears `PR_GET_DUMPABLE`, leaving `/proc/self/*` owned
    // by root until `execve`; temporarily setting dumpable=1 lets the new UID
    // open its own `oom_score_adj`.
    unsafe {
        let mut reset_dumpable = false;
        let mut fd = libc::open(PATH.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);

        if fd < 0
            && libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0) == 0
            && libc::prctl(libc::PR_SET_DUMPABLE, 1, 0, 0, 0) == 0
        {
            reset_dumpable = true;
            fd = libc::open(PATH.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
        }

        if fd >= 0 {
            let _ = libc::write(fd, bytes.as_ptr().cast(), bytes.len());
            let _ = libc::close(fd);
        }

        if reset_dumpable {
            let _ = libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
        }
    }
}

/// `command` as the shell runs it in `cwd`, for a command session: the
/// terminal gives it its stdio and its own session and process group.
pub(crate) fn session_command(command: &str, cwd: Option<&Path>) -> Command {
    let [program, flags] = SHELL;
    shell_command(program, &[flags], command, cwd)
}

enum Ended {
    Exited(std::io::Result<std::process::ExitStatus>),
    TimedOut,
    Cancelled,
}

/// Kills the command's process group and reaps it.
async fn stop(child: &mut Child) -> Option<std::io::Result<std::process::ExitStatus>> {
    if let Some(group) = child.id() {
        kill_group(group).await;
    }

    if let Err(e) = child.start_kill() {
        log::debug!("killing a server command: {e}");
    }

    timeout(KILL_WAIT, child.wait()).await.ok()
}

/// Sends SIGKILL to process group `group`, led by the command's shell.
async fn kill_group(group: u32) {
    let killed = Command::new("kill")
        .args(["-KILL", "--", &format!("-{group}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;

    if let Err(e) = killed {
        log::warn!("killing server command group {group}: {e}");
    }
}

/// The process group of a command still running, killed when dropped.
struct GroupGuard(Option<u32>);

impl Drop for GroupGuard {
    fn drop(&mut self) {
        let Some(group) = self.0 else {
            return;
        };

        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn(kill_group(group));
            }
            Err(_) => log::warn!("server command group {group} left running"),
        }
    }
}

/// Reads `stream` to its end in the background, keeping its last bytes.
fn keep_tail(mut stream: impl AsyncRead + Unpin + Send + 'static) -> JoinHandle<Tail> {
    tokio::spawn(async move {
        let mut kept = Tail::default();
        let mut chunk = [0; 8192];

        while let Ok(read @ 1..) = stream.read(&mut chunk).await {
            kept.push(&chunk[..read]);
        }

        kept
    })
}

/// What a stream's reader kept, once the stream ends or [`OUTPUT_GRACE`]
/// runs out.
async fn collect(reader: Option<JoinHandle<Tail>>) -> String {
    let Some(mut reader) = reader else {
        return String::new();
    };

    match timeout(OUTPUT_GRACE, &mut reader).await {
        Ok(Ok(kept)) => kept.text(),
        Ok(Err(e)) => format!("(the output could not be read: {e})"),
        Err(_) => {
            reader.abort();
            "(the output stayed open after the command ended: something it started in the \
             background still holds it; send its output to a file)"
                .to_owned()
        }
    }
}

/// The last bytes of a stream, and whether earlier ones were dropped.
#[derive(Default)]
pub(crate) struct Tail {
    bytes: Vec<u8>,
    cut: bool,
}

impl Tail {
    pub(crate) fn push(&mut self, chunk: &[u8]) {
        self.bytes.extend_from_slice(chunk);

        if self.bytes.len() > 2 * MAX_OUTPUT {
            let drop = self.bytes.len() - MAX_OUTPUT;
            self.bytes.drain(..drop);
            self.cut = true;
        }
    }

    pub(crate) fn text(&self) -> String {
        let text = String::from_utf8_lossy(&self.bytes);
        let text = text.trim_end();
        let start = text.ceil_char_boundary(text.len().saturating_sub(MAX_OUTPUT));

        match self.cut || start > 0 {
            true => format!("...{}", &text[start..]),
            false => text.to_owned(),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/tools_server_shell.rs"]
mod tests;
