//! Command sessions on this Mac, for `Request::StartSession` and the
//! requests after it: a command in a terminal of its own, run by the login
//! shell like `RunCommand`, whose output the server reads and whose input it
//! types into. A secret goes in only from the secret card here
//! ([`write_secret`]), never over the link. Every output this Mac sends
//! hides the secrets typed into its sessions.

use super::files::folder;
use secrecy::SecretString;
use std::path::Path;
#[cfg(all(unix, not(test)))]
use std::sync::LazyLock;
#[cfg(unix)]
use std::{sync::Arc, time::Duration};
use thingy_proto::desktop::{Reply, SessionRead};
use thingy_terminal::Scrubber;
#[cfg(unix)]
use thingy_terminal::{IDLE, Lifeline, Sessions};

/// The shell, as for `RunCommand`: interactive login zsh, so `PATH` holds
/// what the profiles add.
#[cfg(unix)]
const LOGIN_SHELL: [&str; 2] = ["/bin/zsh", "-ilc"];
/// How long a start or a typed line waits for what follows.
#[cfg(unix)]
const FIRST_WAIT: Duration = Duration::from_secs(3);
/// The longest a read waits.
#[cfg(unix)]
const MAX_WAIT: Duration = Duration::from_secs(60);

#[cfg(all(unix, not(test)))]
static SESSIONS: LazyLock<Arc<Sessions<()>>> = LazyLock::new(|| Sessions::new(IDLE));

/// This Mac's sessions.
#[cfg(all(unix, not(test)))]
fn sessions() -> Arc<Sessions<()>> {
    SESSIONS.clone()
}

// Each test thread has sessions of its own, so a test that ends a link,
// which stops them all, leaves another test's alone.
#[cfg(all(unix, test))]
thread_local! {
    static SESSIONS: Arc<Sessions<()>> = Sessions::new(IDLE);
}

#[cfg(all(unix, test))]
fn sessions() -> Arc<Sessions<()>> {
    SESSIONS.with(Arc::clone)
}

/// Starts `command` in `cwd` or else the home folder.
pub(super) async fn start(command: &str, cwd: Option<&Path>) -> Reply {
    let dir = match folder(cwd, dirs::home_dir().as_deref()) {
        Ok(dir) => dir,
        Err(reason) => return failed(reason),
    };

    #[cfg(unix)]
    {
        let [program, flags] = LOGIN_SHELL;
        let mut shell = tokio::process::Command::new(program);
        shell
            .arg(flags)
            .arg(command)
            .current_dir(&dir)
            .env("TERM", "dumb")
            .env("NO_COLOR", "1");
        let lifeline = Lifeline::attach(&mut shell);
        let shown = cwd.map(|cwd| cwd.display().to_string()).unwrap_or_default();

        match sessions().start((), shell, command, shown) {
            Ok((number, session)) => {
                let output = session.read(FIRST_WAIT, &others()).await;
                let mut read = to_read(number, output);

                if read.running {
                    read.watch = super::leftovers::keep(lifeline).await;
                }

                Reply::Session(read)
            }
            Err(e) => failed(format!("The command could not start: {e}")),
        }
    }

    #[cfg(not(unix))]
    {
        let _ = (command, dir);
        failed("Command sessions need a Mac.".to_owned())
    }
}

/// What session `number` printed since the last read.
pub(super) async fn read(number: u32, wait_ms: u32) -> Reply {
    #[cfg(unix)]
    {
        let Some(session) = sessions().get(&(), number) else {
            return missing(number);
        };
        let wait = Duration::from_millis(wait_ms.into()).min(MAX_WAIT);
        let output = session.read(wait, &others()).await;
        Reply::Session(to_read(number, output))
    }

    #[cfg(not(unix))]
    {
        let _ = wait_ms;
        missing(number)
    }
}

/// Types `text` and Enter into session `number`, then reads what followed.
pub(super) async fn write(number: u32, text: &str) -> Reply {
    #[cfg(unix)]
    {
        let Some(session) = sessions().get(&(), number) else {
            return missing(number);
        };

        if let Err(e) = session.write_line(text).await {
            return failed(format!("Could not type into mac-{number}: {e}"));
        }

        let output = session.read(FIRST_WAIT, &others()).await;
        Reply::Session(to_read(number, output))
    }

    #[cfg(not(unix))]
    {
        let _ = text;
        missing(number)
    }
}

/// Stops session `number`.
pub(super) fn stop(number: u32) -> Reply {
    #[cfg(unix)]
    let stopped = sessions().stop(&(), number);
    #[cfg(not(unix))]
    let stopped = false;

    match stopped {
        true => Reply::Done {
            detail: format!("Stopped mac-{number}."),
        },
        false => missing(number),
    }
}

/// Stops every session, as the link to the server ended.
pub fn stop_all() {
    #[cfg(unix)]
    sessions().stop_all(&());
}

/// The command line and folder of session `number`, as the secret card
/// shows them, while it runs.
pub fn describe(number: u32) -> Option<(String, String)> {
    #[cfg(unix)]
    {
        sessions()
            .get(&(), number)
            .filter(|session| session.running())
            .map(|session| (session.command.clone(), session.cwd.clone()))
    }

    #[cfg(not(unix))]
    {
        let _ = number;
        None
    }
}

/// Types `secret` into session `number` with the terminal's echo off;
/// returns its length in characters. The secret is kept only to hide it
/// from what the sessions print, and zeroed with the session.
pub async fn write_secret(number: u32, secret: SecretString) -> Result<usize, String> {
    #[cfg(unix)]
    {
        let session = sessions()
            .get(&(), number)
            .filter(|session| session.running())
            .ok_or_else(|| format!("mac-{number} is no longer running."))?;

        session
            .write_secret(secret)
            .await
            .map_err(|e| format!("Could not type into mac-{number}: {e}"))
    }

    #[cfg(not(unix))]
    {
        let _ = secret;
        Err(format!("mac-{number} is no longer running."))
    }
}

/// Hides the secrets typed into this Mac's sessions from `text`, output of
/// another command on its way to the server.
pub(super) fn scrub(text: String) -> String {
    let secrets = others();

    if secrets.is_empty() {
        return text;
    }

    Scrubber::new(&secrets).scrub(&text).into_owned()
}

/// Every secret typed into a session here.
fn others() -> Vec<SecretString> {
    #[cfg(unix)]
    {
        sessions().secrets(|_| true)
    }

    #[cfg(not(unix))]
    {
        Vec::new()
    }
}

#[cfg(unix)]
fn to_read(number: u32, output: thingy_terminal::Output) -> SessionRead {
    SessionRead {
        session: number,
        output: output.text,
        running: output.ended.is_none(),
        exit_code: output.ended.and_then(|ended| ended.exit_code()),
        watch: None,
    }
}

fn missing(number: u32) -> Reply {
    failed(format!(
        "There is no session mac-{number}: it ended, was stopped or was left alone too long."
    ))
}

fn failed(reason: String) -> Reply {
    Reply::Failed {
        reason,
        missing: None,
    }
}

#[cfg(test)]
#[path = "../tests/desktop_sessions.rs"]
mod tests;
