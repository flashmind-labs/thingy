//! A stdio MCP server the user added to run on this Mac, for
//! `Request::McpStdio`. The server's assistant asks for it on a stream of its
//! own; this starts the process with the `PATH` of the user's login shell, so
//! `npx` and `uvx` from Homebrew are found, then passes the stream's bytes to
//! its standard input and its standard output back, unchanged, until either
//! side ends. Ending the stream stops the process and all it started.

use super::{brew::tail, shell};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, PoisonError},
};
use thingy_proto::desktop::{Reply, StdioEnv, write_frame};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite},
    process::{Child, Command},
    sync::OnceCell,
};

/// The most of the process's standard error kept, from its end, for the log.
const STDERR_TAIL: usize = 2000;
/// How long reading the login shell's `PATH` may take.
const PATH_TIMEOUT_SECS: u64 = 15;

/// The login shell's `PATH`, read once per launch.
static LOGIN_PATH: OnceCell<Option<String>> = OnceCell::const_new();

/// Starts `command` with `args` and `env`, answers `Done` or `Failed` on
/// `send`, then bridges the stream and the process until either ends.
pub async fn bridge(
    command: &str,
    args: &[String],
    env: StdioEnv,
    mut send: impl AsyncWrite + Unpin,
    mut recv: impl AsyncRead + Unpin,
) -> std::io::Result<()> {
    let home = dirs::home_dir();
    let path = login_path().await;
    let mut child = match spawn(command, args, env, home.as_deref(), path.as_deref()) {
        Ok(child) => child,
        Err(reason) => {
            log::info!("mcp: {command} did not start: {reason}");
            let failed = Reply::Failed {
                reason,
                missing: None,
            };
            return write_frame(&mut send, &failed).await;
        }
    };
    let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return write_frame(&mut send, &failed("Its input and output were not open.")).await;
    };
    let said = Arc::new(Mutex::new(String::new()));

    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(keep_tail(stderr, said.clone()));
    }

    log::info!("mcp: started {command} for the assistant");
    write_frame(
        &mut send,
        &Reply::Done {
            detail: format!("Started {command}."),
        },
    )
    .await?;

    let ended = tokio::select! {
        to = tokio::io::copy(&mut recv, &mut stdin) => format!("the server ended the stream ({to:?})"),
        from = tokio::io::copy(&mut stdout, &mut send) => format!("it closed its output ({from:?})"),
    };
    stop(&mut child).await;
    let said = said.lock().unwrap_or_else(PoisonError::into_inner).clone();
    log::info!(
        "mcp: {command} stopped: {ended}; it said: {}",
        tail(said.trim(), STDERR_TAIL)
    );
    Ok(())
}

/// Starts a local MCP child process with the login shell's `PATH` and
/// captures the end of its standard error.
pub(super) async fn spawn_local(
    command: &str,
    args: &[String],
    env: StdioEnv,
) -> Result<(Child, Arc<Mutex<String>>), String> {
    let home = dirs::home_dir();
    let path = login_path().await;
    let mut child = spawn(command, args, env, home.as_deref(), path.as_deref())?;
    let said = Arc::new(Mutex::new(String::new()));

    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(keep_tail(stderr, said.clone()));
    }

    Ok((child, said))
}

/// Stops a local MCP child process and its process group.
pub(super) async fn stop_local(child: &mut Child) {
    stop(child).await;
}

/// The last words of `said`, trimmed to `STDERR_TAIL` bytes.
pub(super) fn stderr_tail(said: &Mutex<String>) -> String {
    let text = said.lock().unwrap_or_else(PoisonError::into_inner).clone();
    tail(text.trim(), STDERR_TAIL)
}

fn failed(reason: &str) -> Reply {
    Reply::Failed {
        reason: reason.to_owned(),
        missing: None,
    }
}

/// Starts the process in the home folder, in a process group of its own.
fn spawn(
    command: &str,
    args: &[String],
    env: StdioEnv,
    home: Option<&Path>,
    path: Option<&str>,
) -> Result<Child, String> {
    let program = expand(command, home);
    let mut process = Command::new(&program);
    process
        .args(args.iter().map(|arg| expand(arg, home)))
        .envs(env.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    if let Some(path) = path {
        process.env("PATH", path);
    }

    if let Some(home) = home {
        process.current_dir(home);
    }

    #[cfg(unix)]
    process.process_group(0);

    process.spawn().map_err(|e| {
        format!(
            "{} could not start on the Mac: {e}. Check that it is installed.",
            program.display()
        )
    })
}

/// `word` with a leading `~` read as `home`.
pub(super) fn expand(word: &str, home: Option<&Path>) -> PathBuf {
    match (word.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_path_buf(),
        (Some(rest), Some(home)) if rest.starts_with('/') => home.join(&rest[1..]),
        _ => PathBuf::from(word),
    }
}

/// The login shell's `PATH`, or `None` to keep this app's own.
async fn login_path() -> Option<String> {
    LOGIN_PATH
        .get_or_init(|| async {
            match shell::run(r#"printf '%s' "$PATH""#, None, PATH_TIMEOUT_SECS).await {
                Reply::Ran(run) if run.exit_code == Some(0) && !run.stdout.trim().is_empty() => {
                    Some(run.stdout.trim().to_owned())
                }
                other => {
                    log::info!("mcp: no login shell PATH, keeping the app's: {other:?}");
                    None
                }
            }
        })
        .await
        .clone()
}

/// Stops the process and everything it started.
async fn stop(child: &mut Child) {
    shell::kill_group(child);
    let _ = child.wait().await;
}

/// Keeps the end of what `stream` writes in `said`.
async fn keep_tail(mut stream: impl AsyncRead + Unpin, said: Arc<Mutex<String>>) {
    let mut chunk = [0u8; 1024];

    while let Ok(read) = stream.read(&mut chunk).await {
        if read == 0 {
            break;
        }

        let mut kept = said.lock().unwrap_or_else(PoisonError::into_inner);
        kept.push_str(&String::from_utf8_lossy(&chunk[..read]));

        if kept.len() > STDERR_TAIL * 2 {
            *kept = tail(&kept, STDERR_TAIL);
        }
    }
}

#[cfg(test)]
#[path = "../tests/desktop_mcp.rs"]
pub(crate) mod tests;
