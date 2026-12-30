//! One command running in a terminal of its own, with its input open: what
//! it prints is kept until read, a line can be typed into it, and a secret
//! can be typed with the terminal's echo off.

use crate::scrub::Scrubber;
use rustix::{
    process::{Pid, Signal, kill_process_group},
    termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr},
};
use secrecy::{ExposeSecret, SecretString};
use std::{
    io,
    os::fd::{AsFd, OwnedFd},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Child,
    sync::{Notify, mpsc, oneshot},
    time::{sleep, timeout_at},
};

/// The most of a read the reader gets, from its end.
pub const MAX_OUTPUT: usize = 6000;
/// The most output kept unread; older bytes are dropped.
const MAX_UNREAD: usize = 64 * 1024;
/// How long output must stop before a read returns what came.
const QUIET: Duration = Duration::from_millis(300);
/// How long the terminal keeps its echo off after a secret, so the line
/// discipline has taken the secret before echo comes back.
const ECHO_SETTLE: Duration = Duration::from_millis(300);
/// How long output may still come once the command ended.
const EXIT_GRACE: Duration = Duration::from_millis(300);
/// Lines waiting to be typed. Who types one more waits too.
const TYPING_QUEUE: usize = 8;
/// The terminal's size: wide, so lines are not wrapped.
const ROWS: u16 = 50;
const COLUMNS: u16 = 200;

/// How a session's command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It exited with this code.
    Exited(i32),
    /// A signal ended it, or it could not be waited for.
    Killed,
}

impl Ended {
    pub fn exit_code(self) -> Option<i32> {
        match self {
            Self::Exited(code) => Some(code),
            Self::Killed => None,
        }
    }
}

/// What one read got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// What the command printed since the last read, secrets hidden, at
    /// most [`MAX_OUTPUT`] characters from its end.
    pub text: String,
    /// `None` while it runs.
    pub ended: Option<Ended>,
}

/// Something to type, and who waits until it is.
struct Typing {
    text: Typed,
    done: oneshot::Sender<io::Result<()>>,
}

enum Typed {
    Line(String),
    /// Typed with the terminal's echo off.
    Secret(SecretString),
}

/// A command in a terminal.
pub struct Session {
    /// The command line, as the assistant gave it.
    pub command: String,
    /// Its folder, as given; empty when none was.
    pub cwd: String,
    /// The process group: the command leads a session of its own.
    group: Option<Pid>,
    /// What to type, for the task that owns the input.
    typing: mpsc::Sender<Typing>,
    state: Mutex<State>,
    changed: Notify,
}

struct State {
    /// The terminal's own side, kept for its settings until the command ends.
    terminal: Option<OwnedFd>,
    /// The secrets typed into it, hidden from every read of it and kept
    /// until the session is dropped, which zeroes them.
    secrets: Vec<SecretString>,
    last_used: Instant,
    unread: Vec<u8>,
    /// Unread output was dropped for room.
    cut: bool,
    ended: Option<Ended>,
}

impl Session {
    /// Starts `command`, which must not have set its stdio, in a new
    /// terminal. `line` and `cwd` say what it is, for the user.
    pub fn start(
        command: tokio::process::Command,
        line: impl Into<String>,
        cwd: impl Into<String>,
    ) -> io::Result<Arc<Self>> {
        let (pty, pts) = pty_process::open().map_err(io::Error::other)?;
        pty.resize(pty_process::Size::new(ROWS, COLUMNS))
            .map_err(io::Error::other)?;
        let terminal = pts.as_fd().try_clone_to_owned()?;
        let child = pty_process::Command::from(command)
            .spawn(pts)
            .map_err(io::Error::other)?;
        let group = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .and_then(Pid::from_raw);
        let (output, input) = pty.into_split();
        let (typing, typings) = mpsc::channel(TYPING_QUEUE);

        let session = Arc::new(Self {
            command: line.into(),
            cwd: cwd.into(),
            group,
            typing,
            state: Mutex::new(State {
                terminal: Some(terminal),
                secrets: Vec::new(),
                last_used: Instant::now(),
                unread: Vec::new(),
                cut: false,
                ended: None,
            }),
            changed: Notify::new(),
        });
        tokio::spawn(drive(Arc::downgrade(&session), child, output));
        tokio::spawn(type_all(Arc::downgrade(&session), typings, input));

        Ok(session)
    }

    /// What it printed since the last read, waiting up to `wait` for
    /// something and then until it goes quiet. `others` are secrets typed
    /// elsewhere, hidden here too.
    pub async fn read(&self, wait: Duration, others: &[SecretString]) -> Output {
        self.touch();
        let deadline = tokio::time::Instant::now() + wait;
        let mut seen = 0;
        let mut quiet_at = deadline;

        loop {
            let changed = self.changed.notified();
            let (len, ended) = {
                let state = lock(&self.state);
                (state.unread.len(), state.ended)
            };

            if ended.is_some() {
                break;
            }

            if len > seen {
                seen = len;
                quiet_at = (tokio::time::Instant::now() + QUIET).min(deadline);
            }

            // Nothing yet: wait for the deadline; something: until it goes quiet.
            let limit = if len == 0 { deadline } else { quiet_at };
            if timeout_at(limit, changed).await.is_err() {
                break;
            }
        }

        self.take(others)
    }

    /// Types `text` and Enter.
    pub async fn write_line(&self, text: &str) -> io::Result<()> {
        self.type_in(Typed::Line(text.to_owned())).await
    }

    async fn type_in(&self, text: Typed) -> io::Result<()> {
        self.touch();
        let gone = || io::Error::other("the terminal closed");
        let (done, typed) = oneshot::channel();
        self.typing
            .send(Typing { text, done })
            .await
            .map_err(|_| gone())?;
        typed.await.map_err(|_| gone())?
    }

    /// Types `secret` and Enter with the terminal's echo off, and keeps the
    /// secret to hide it from what the session prints. Returns its length in
    /// characters.
    pub async fn write_secret(&self, secret: SecretString) -> io::Result<usize> {
        let chars = secret.expose_secret().chars().count();
        self.type_in(Typed::Secret(secret)).await?;
        Ok(chars)
    }

    /// Turns the echo off for `secret`, and hides it from now on; returns whether it was on.
    fn expect_secret(&self, secret: &SecretString) -> io::Result<bool> {
        let echoed = self.set_echo(false)?;
        // Before it is typed: the command can print it back at once.
        lock(&self.state).secrets.push(secret.clone());
        Ok(echoed)
    }

    /// Turns the terminal's echo on or off; returns whether it was on.
    fn set_echo(&self, on: bool) -> io::Result<bool> {
        let state = lock(&self.state);
        let Some(terminal) = &state.terminal else {
            return Ok(false);
        };
        let mut settings = tcgetattr(terminal)?;
        let was = settings.local_modes.contains(LocalModes::ECHO);

        if was != on {
            settings.local_modes.set(LocalModes::ECHO, on);
            tcsetattr(terminal, OptionalActions::Now, &settings)?;
        }

        Ok(was)
    }

    /// The secrets typed into it, for hiding them elsewhere too.
    pub fn secrets(&self) -> Vec<SecretString> {
        lock(&self.state).secrets.clone()
    }

    /// Whether it still runs.
    pub fn running(&self) -> bool {
        lock(&self.state).ended.is_none()
    }

    /// When it was last started, read or typed into.
    pub fn last_used(&self) -> Instant {
        lock(&self.state).last_used
    }

    /// Kills the command and everything in its process group.
    pub fn stop(&self) {
        let Some(group) = self.group else {
            return;
        };

        if self.running()
            && let Err(e) = kill_process_group(group, Signal::KILL)
        {
            log::debug!("stopping a command session: {e}");
        }
    }

    fn touch(&self) {
        lock(&self.state).last_used = Instant::now();
    }

    /// Takes the unread output, hiding secrets, holding back an unfinished
    /// character or secret while the command still runs.
    fn take(&self, others: &[SecretString]) -> Output {
        let mut state = lock(&self.state);
        let own = Scrubber::new(state.secrets.iter().chain(others));
        let mut bytes = std::mem::take(&mut state.unread);

        if state.ended.is_none() {
            let held = held_back(&bytes, &own);
            state.unread = bytes.split_off(bytes.len() - held);
        }

        let cut = std::mem::take(&mut state.cut);
        let ended = state.ended;
        drop(state);

        let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
        let text = own.scrub(&text);
        let start = text.len().saturating_sub(MAX_OUTPUT);
        let start = (start..=text.len())
            .find(|at| text.is_char_boundary(*at))
            .unwrap_or(text.len());
        let text = match cut || start > 0 {
            true => format!("...{}", &text[start..]),
            false => text.into_owned(),
        };

        Output { text, ended }
    }

    fn push(&self, chunk: &[u8]) {
        let mut state = lock(&self.state);
        state.unread.extend_from_slice(chunk);

        if state.unread.len() > MAX_UNREAD {
            let drop = state.unread.len() - MAX_UNREAD;
            state.unread.drain(..drop);
            state.cut = true;
        }

        drop(state);
        self.changed.notify_waiters();
    }

    fn end(&self, ended: Ended) {
        {
            let mut state = lock(&self.state);
            state.ended = Some(ended);
            state.terminal = None;
        }
        self.changed.notify_waiters();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Bytes at the end of `bytes` to keep for the next read: an unfinished
/// UTF-8 character, or what could be the start of a secret.
fn held_back(bytes: &[u8], scrub: &Scrubber) -> usize {
    let unfinished_char = match std::str::from_utf8(bytes) {
        Err(e) if e.error_len().is_none() => bytes.len() - e.valid_up_to(),
        _ => 0,
    };

    unfinished_char.max(scrub.unfinished(bytes))
}

/// Types what `session` sends into its terminal, one at a time, until it is dropped.
async fn type_all(
    session: Weak<Session>,
    mut typings: mpsc::Receiver<Typing>,
    mut input: pty_process::OwnedWritePty,
) {
    while let Some(Typing { text, mut done }) = typings.recv().await {
        let typed = match text {
            Typed::Line(line) => type_one(&mut input, line.as_bytes(), &mut done).await,
            Typed::Secret(secret) => type_secret(&session, &mut input, &secret, &mut done).await,
        };
        // Who asked may be gone.
        let _ = done.send(typed);
    }
}

/// Types `secret` with the echo off, which comes back also when nobody waits any more.
async fn type_secret(
    session: &Weak<Session>,
    input: &mut pty_process::OwnedWritePty,
    secret: &SecretString,
    done: &mut oneshot::Sender<io::Result<()>>,
) -> io::Result<()> {
    let Some(echoed) = session.upgrade().map(|s| s.expect_secret(secret)) else {
        return Ok(());
    };
    let echoed = echoed?;
    let typed = type_one(input, secret.expose_secret().as_bytes(), done).await;

    if echoed {
        sleep(ECHO_SETTLE).await;

        if let Some(session) = session.upgrade() {
            session.set_echo(true)?;
        }
    }

    typed
}

/// Types `text` and Enter, unless who waits for `done` goes first.
async fn type_one(
    input: &mut pty_process::OwnedWritePty,
    text: &[u8],
    done: &mut oneshot::Sender<io::Result<()>>,
) -> io::Result<()> {
    let typing = async {
        input.write_all(text).await?;
        input.write_all(b"\r").await?;
        input.flush().await
    };

    tokio::select! {
        biased;
        () = done.closed() => Err(io::ErrorKind::Interrupted.into()),
        typed = typing => typed,
    }
}

/// Reads the terminal into `session` until the command ends, then records
/// how it ended.
async fn drive(session: Weak<Session>, mut child: Child, mut output: pty_process::OwnedReadPty) {
    let mut chunk = [0; 8192];

    let status = loop {
        tokio::select! {
            read = output.read(&mut chunk) => match read {
                Ok(read @ 1..) => match session.upgrade() {
                    Some(session) => session.push(&chunk[..read]),
                    None => return,
                },
                // The terminal closed (EIO on Linux once the command is gone).
                _ => break child.wait().await,
            },
            status = child.wait() => {
                // What it printed last may still be on its way.
                let until = tokio::time::Instant::now() + EXIT_GRACE;
                while let Ok(Ok(read @ 1..)) = timeout_at(until, output.read(&mut chunk)).await {
                    if let Some(session) = session.upgrade() {
                        session.push(&chunk[..read]);
                    }
                }
                break status;
            }
        }
    };

    let ended = match status {
        Ok(status) => status.code().map_or(Ended::Killed, Ended::Exited),
        Err(_) => Ended::Killed,
    };

    if let Some(session) = session.upgrade() {
        session.end(ended);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
