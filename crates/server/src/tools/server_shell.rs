//! A shell command on Thingy's own Linux server: `server_run_command` runs it
//! with `bash -lc` inside the server's container, as root, and returns its
//! exit code and the end of its output. The Mac has its own tool,
//! `mac_run_command`.
//!
//! It runs without asking: the user chose that, as for the Mac tool. The
//! command gets a small environment of its own, never the server's, so the
//! server's settings are not handed to it by default. That keeps them out of
//! casual reach only: a root command can read anything in the container.
//!
//! The command runs in a process group of its own. Running out of time or a
//! stopped turn kills that group; a normal end leaves it alone, so whatever
//! the command started in the background keeps running.

use super::{
    connect::keep_alive,
    sessions::Place,
    shell::{Call, interactive, report},
};
use crate::protocol::{
    SessionHost,
    desktop::{COMMAND_TIMEOUT_MAX_SECS, CommandRun},
};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::{Child, Command},
    task::JoinHandle,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

pub(crate) const NAME: &str = "server_run_command";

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
/// The browser `agent-browser` drives: Debian's Chromium.
const BROWSER: &str = "/usr/bin/chromium";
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

/// Whether this server can run commands: only inside its container, where
/// the entrypoint made the workspace.
pub(crate) fn available() -> bool {
    Path::new(WORKSPACE).is_dir()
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
        ("AGENT_BROWSER_EXECUTABLE_PATH", BROWSER.to_owned()),
        ("UV_TOOL_DIR", format!("{UV_HOME}/tools")),
        ("UV_TOOL_BIN_DIR", format!("{UV_HOME}/bin")),
        ("UV_PYTHON_INSTALL_DIR", format!("{UV_HOME}/python")),
        ("UV_CACHE_DIR", format!("{UV_HOME}/cache")),
        ("BUN_INSTALL", BUN_HOME.to_owned()),
    ]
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

/// Runs `command` in `cwd` (see [`folder`]) for at most `timeout_secs`, until
/// `cancel` fires.
pub(crate) async fn run(
    command: &str,
    cwd: Option<&Path>,
    timeout_secs: u64,
    cancel: &CancellationToken,
) -> Result<CommandRun, Stopped> {
    run_with(&SHELL, command, cwd, timeout_secs, cancel).await
}

/// Runs `command` with `shell`, which takes [`SCRIPT`] and its arguments.
async fn run_with(
    shell: &[&str],
    command: &str,
    cwd: Option<&Path>,
    timeout_secs: u64,
    cancel: &CancellationToken,
) -> Result<CommandRun, Stopped> {
    let Some((program, args)) = shell.split_first() else {
        return Err(Stopped::Failed(
            "No shell to run the command with.".to_owned(),
        ));
    };
    let limit = Duration::from_secs(timeout_secs.clamp(1, COMMAND_TIMEOUT_MAX_SECS));

    let mut process = shell_command(program, args, command, cwd);
    process
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);

    let mut child = process
        .spawn()
        .map_err(|e| Stopped::Failed(format!("The command could not start: {e}")))?;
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
    let exit_code = match status {
        Some(Ok(status)) => status.code(),
        Some(Err(e)) => {
            return Err(Stopped::Failed(format!(
                "The command could not be waited for: {e}"
            )));
        }
        None => None,
    };

    Ok(CommandRun {
        exit_code,
        stdout: collect(stdout).await,
        stderr: collect(stderr).await,
        timed_out,
    })
}

/// `program` with `args` running [`SCRIPT`] for `command` in `cwd`, with
/// [`command_env`] and nothing else: no stdio set, for a pipe or a terminal.
fn shell_command(program: &str, args: &[&str], command: &str, cwd: Option<&Path>) -> Command {
    let mut process = Command::new(program);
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
        let start = text.len().saturating_sub(MAX_OUTPUT);
        let start = (start..=text.len())
            .find(|at| text.is_char_boundary(*at))
            .unwrap_or(text.len());

        match self.cut || start > 0 {
            true => format!("...{}", &text[start..]),
            false => text.to_owned(),
        }
    }
}

pub(crate) struct ServerCommandTool {
    /// Where `interactive` starts a session; `None` for an agent's calls.
    pub(crate) sessions: Option<Place>,
}

#[async_trait]
impl Tool for ServerCommandTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        "Run a shell command on Thingy's own Linux server (Debian, in a container), not on the \
         user's Mac: use mac_run_command for the Mac. It runs as root with bash -lc and returns \
         its exit code and the end of its stdout and stderr. You fully own this machine: \
         install with apt-get install -y, npm install -g, pip, run services. Without \
         interactive it takes no input (pass flags such as -y). With interactive: true it starts \
         in a terminal of its own with its input open and returns a session such as server-1 \
         and its first output: use command_session to read it and type lines, and ask_secret \
         when it asks for a password or code. It runs in /data/workspace unless cwd \
         is given, for at most timeout_secs (default 900, also the most); a command still \
         running then is stopped with everything in its process group. Only /data survives a \
         redeploy: keep files, clones and installs you want to keep under /data/workspace \
         (npm -g already installs there); anything else, apt packages included, is gone after \
         one. To keep something running after the command returns, such as a bridge or a \
         server, detach it with its output in a file: setsid nohup CMD > \
         /data/workspace/CMD.log 2>&1 &. Node (npx), uv (uvx, Pythons on demand), Bun (bunx), git, python3, curl and jq are installed, and \
         agent-browser drives a headless Chromium: agent-browser open https://example.com, \
         then agent-browser snapshot -i for the page's elements with refs such as @e2, then \
         agent-browser click @e2 or agent-browser fill @e3 \"text\", snapshot again after each \
         change, and agent-browser close when done."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "The command line, as typed in bash."
                },
                "cwd": {
                    "type": "string",
                    "description": "The folder to run in; a relative one is inside /data/workspace. Default /data/workspace."
                },
                "timeout_secs": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": COMMAND_TIMEOUT_MAX_SECS,
                    "description": "Seconds before it is stopped. Default 900, the most."
                },
                "interactive": {
                    "type": "boolean",
                    "description": "Keep it running with its input open, as a session, for logins and prompts. timeout_secs does not apply."
                }
            },
            "required": ["command"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(COMMAND_TIMEOUT_MAX_SECS + 30)
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("command").and_then(Value::as_str) {
            Some(command) => format!("Running {} on the server", command.trim()),
            None => "Running a command on the server".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let call = match Call::try_from(&ctx.args) {
            Ok(call) => call,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        if interactive(&ctx.args) {
            let started = match &self.sessions {
                Some(place) => place.start(SessionHost::Server, &call).await,
                None => Err("Interactive commands are not available here.".to_owned()),
            };

            return Ok(match started {
                Ok(said) => ToolResult::success(id, said),
                Err(reason) => ToolResult::failure(id, reason),
            });
        }

        let cancel = ctx.cancel_token().clone();
        let ran = keep_alive(
            &ctx,
            "Running a command on the server",
            run(
                &call.command,
                call.cwd.as_deref(),
                call.timeout_secs,
                &cancel,
            ),
        )
        .await;

        Ok(match ran {
            Ok(run) if run.timed_out => ToolResult::failure(id, report(&run)),
            Ok(run) => ToolResult::success(id, report(&run)),
            Err(Stopped::Cancelled) => {
                ToolResult::failure(id, "The turn was stopped, and the command with it.")
            }
            Err(Stopped::Failed(reason)) => ToolResult::failure(id, reason),
        })
    }
}

#[cfg(test)]
#[path = "../tests/tools_server_shell.rs"]
mod tests;
