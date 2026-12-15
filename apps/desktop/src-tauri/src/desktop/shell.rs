//! A shell command on this computer, for `Request::RunCommand`. It runs with
//! the user's login shell, so `PATH` holds what their profile adds, such as
//! Homebrew, with no input and in a process group of its own, so a timeout
//! kills everything it started. Only the end of each stream is kept.

use super::brew::tail;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use thingy_proto::desktop::{COMMAND_TIMEOUT_MAX_SECS, CommandRun, Reply};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::{Child, Command},
    task::JoinHandle,
    time::timeout,
};

/// The login shell and how it takes a command.
const LOGIN_SHELL: [&str; 2] = ["/bin/zsh", "-lc"];
/// The most of each stream a reply carries, from its end.
const MAX_OUTPUT: usize = 6000;
/// How long the output may stay open after the command ended, held by
/// something it left running in the background.
const OUTPUT_GRACE: Duration = Duration::from_secs(2);

/// Runs `command` with the login shell, in `cwd` or else the home folder.
pub(crate) async fn run(command: &str, cwd: Option<&Path>, timeout_secs: u64) -> Reply {
    run_with(&LOGIN_SHELL, command, cwd, timeout_secs).await
}

/// Runs `command` as the last argument of `shell`.
async fn run_with(shell: &[&str], command: &str, cwd: Option<&Path>, timeout_secs: u64) -> Reply {
    let Some((program, args)) = shell.split_first() else {
        return failed("No shell to run the command with.".to_owned());
    };
    let home = dirs::home_dir();
    let dir = match folder(cwd, home.as_deref()) {
        Ok(dir) => dir,
        Err(reason) => return failed(reason),
    };
    let limit = Duration::from_secs(timeout_secs.clamp(1, COMMAND_TIMEOUT_MAX_SECS));

    let mut shell = Command::new(program);
    shell
        .args(args)
        .arg(command)
        .current_dir(&dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    shell.process_group(0);

    let mut child = match shell.spawn() {
        Ok(child) => child,
        Err(e) => return failed(format!("The command could not start: {e}")),
    };
    let stdout = child.stdout.take().map(keep_tail);
    let stderr = child.stderr.take().map(keep_tail);

    let (status, timed_out) = match timeout(limit, child.wait()).await {
        Ok(status) => (status, false),
        Err(_) => {
            kill_group(&mut child);
            (child.wait().await, true)
        }
    };
    let status = match status {
        Ok(status) => status,
        Err(e) => return failed(format!("The command could not be waited for: {e}")),
    };

    Reply::Ran(CommandRun {
        exit_code: status.code(),
        stdout: collect(stdout).await,
        stderr: collect(stderr).await,
        timed_out,
    })
}

/// Where the command runs: `cwd` with a leading `~` read as `home`, else
/// `home`. It must be a folder that exists.
fn folder(cwd: Option<&Path>, home: Option<&Path>) -> Result<PathBuf, String> {
    let home_or = |rest: &Path| match home {
        Some(home) => Ok(home.join(rest)),
        None => Err("This computer has no home folder to run the command in.".to_owned()),
    };
    let dir = match cwd {
        None => home_or(Path::new(""))?,
        Some(cwd) => match cwd.strip_prefix("~") {
            Ok(rest) => home_or(rest)?,
            Err(_) => cwd.to_path_buf(),
        },
    };

    match dir.is_dir() {
        true => Ok(dir),
        false => Err(format!("{} is not a folder on this Mac.", dir.display())),
    }
}

/// Kills the command and everything in its process group.
fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    if let Some(group) = child.id().and_then(|id| i32::try_from(id).ok()) {
        // SAFETY: killpg only sends a signal. The child leads its own group
        // (`process_group(0)`) and is not reaped until the wait after this,
        // so `group` is still its group and no other.
        if unsafe { libc::killpg(group, libc::SIGKILL) } == 0 {
            return;
        }
    }

    if let Err(e) = child.start_kill() {
        log::debug!("killing a command that ran out of time: {e}");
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

/// What a stream's reader kept, once the stream ends or `OUTPUT_GRACE` runs
/// out; a reader still waiting then is stopped with what it has lost.
async fn collect(reader: Option<JoinHandle<Tail>>) -> String {
    let Some(mut reader) = reader else {
        return String::new();
    };

    match timeout(OUTPUT_GRACE, &mut reader).await {
        Ok(Ok(kept)) => kept.text(),
        Ok(Err(e)) => format!("(the output could not be read: {e})"),
        Err(_) => {
            reader.abort();
            "(the output stayed open after the command ended: something it started still \
             holds it)"
                .to_owned()
        }
    }
}

/// The last bytes of a stream, and whether earlier ones were dropped.
#[derive(Default)]
struct Tail {
    bytes: Vec<u8>,
    cut: bool,
}

impl Tail {
    fn push(&mut self, chunk: &[u8]) {
        self.bytes.extend_from_slice(chunk);

        if self.bytes.len() > 2 * MAX_OUTPUT {
            let drop = self.bytes.len() - MAX_OUTPUT;
            self.bytes.drain(..drop);
            self.cut = true;
        }
    }

    fn text(&self) -> String {
        let text = String::from_utf8_lossy(&self.bytes);
        let text = tail(text.trim_end(), MAX_OUTPUT);

        match self.cut && !text.starts_with("...") {
            true => format!("...{text}"),
            false => text,
        }
    }
}

fn failed(reason: String) -> Reply {
    Reply::Failed {
        reason,
        missing: None,
    }
}

#[cfg(test)]
#[path = "../tests/desktop_shell.rs"]
mod tests;
