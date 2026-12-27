//! The browser agents use on the server: one Chrome for each user, run by
//! `agent-browser`, with its sign-ins kept on the data volume.
//!
//! The user can watch it and take it over ([`watch`]). While they have it
//! ([`Hold`]), the agent's commands wait, so it reads nothing of a sign-in.

mod stream;

pub(crate) use stream::watch;

use crate::tools::server_shell;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    process::Command,
    sync::{Mutex as AsyncMutex, Notify, watch as channel},
    time::timeout,
};

/// Where the sign-ins are kept, a folder for each user.
const ROOT: &str = "/data/browser";
/// Chrome closes after this long with nothing done in it, which frees its memory.
const IDLE: Duration = Duration::from_secs(15 * 60);
/// How long one command may take.
const COMMAND: Duration = Duration::from_secs(60);
/// What Chrome leaves in a profile it did not close, which stops the next start.
const LOCKS: [&str; 3] = ["SingletonLock", "SingletonCookie", "SingletonSocket"];

/// How this server runs browsers.
#[derive(Clone, Debug)]
pub struct BrowserHost {
    /// The `agent-browser` program.
    pub program: PathBuf,
    /// Where the profiles are kept.
    pub root: PathBuf,
}

impl BrowserHost {
    /// The browser of this server; `None` outside its container.
    pub(crate) fn find() -> Option<Self> {
        server_shell::available().then(|| Self {
            program: "agent-browser".into(),
            root: ROOT.into(),
        })
    }
}

/// Every user's browser.
pub(crate) struct Browsers {
    host: Option<BrowserHost>,
    users: Mutex<HashMap<String, Arc<Browser>>>,
}

impl Browsers {
    pub(crate) fn new(host: Option<BrowserHost>) -> Self {
        Self {
            host,
            users: Mutex::default(),
        }
    }

    /// The browser of `user`, `None` when this server has none.
    pub(crate) fn of(&self, user: &str) -> Option<Arc<Browser>> {
        let host = self.host.as_ref()?;
        let mut users = crate::lock(&self.users);
        let browser = users
            .entry(user.to_owned())
            .or_insert_with(|| Arc::new(Browser::new(host, user)));
        Some(browser.clone())
    }
}

/// Where a browser is, for those who watch it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct State {
    /// The port its live pictures come from, while a page is open.
    port: Option<u16>,
    /// How many hold it for the user.
    holds: usize,
}

/// One user's browser.
pub(crate) struct Browser {
    program: PathBuf,
    profile: PathBuf,
    session: String,
    /// Held while a command runs. True once this server cleared what an
    /// earlier one left.
    ready: AsyncMutex<bool>,
    state: channel::Sender<State>,
    handed_back: Notify,
}

impl Browser {
    fn new(host: &BrowserHost, user: &str) -> Self {
        // A user's id may hold what a session or a folder name cannot.
        let name = &blake3::hash(user.as_bytes()).to_hex()[..16];

        Self {
            program: host.program.clone(),
            profile: host.root.join(name),
            session: format!("thingy-{name}"),
            ready: AsyncMutex::new(false),
            state: channel::Sender::new(State::default()),
            handed_back: Notify::new(),
        }
    }

    fn is_open(&self) -> bool {
        self.state.borrow().port.is_some()
    }

    /// Takes the browser for the user until the hold drops. A command that
    /// runs now still ends; no other starts.
    fn hold(self: &Arc<Self>) -> Hold {
        self.state.send_modify(|state| state.holds += 1);
        Hold(self.clone())
    }

    /// Takes the browser for the user to sign in, once no command runs;
    /// `None` when no page is open.
    pub(crate) async fn hold_open(self: &Arc<Self>) -> Option<Hold> {
        let _turn = self.turn().await;
        self.refresh().await;
        self.is_open().then(|| self.hold())
    }

    /// Resolves when the user hands the browser back from the panel.
    pub(crate) async fn handed_back(&self) {
        self.handed_back.notified().await
    }

    /// Opens `url`, starting Chrome when it is not running.
    pub(crate) async fn open(&self, url: &str) -> Result<(), String> {
        let mut ready = self.turn().await;

        if !*ready {
            // One left by a server that stopped would keep the profile.
            let _ = self.send(&json!(["close"])).await;
            make_private(&self.profile).await?;
            clear_locks(&self.profile).await?;
            *ready = true;
        }

        let opened = self.send(&json!(["open", url])).await;
        // A page that failed to load still leaves Chrome open, to watch.
        self.refresh().await;
        opened.map(|_| ())
    }

    /// Runs one `agent-browser` command on the open page: its name and
    /// arguments. Returns what it says.
    pub(crate) async fn command(&self, command: Value) -> Result<Value, String> {
        let _turn = self.turn().await;
        // It closes when nothing is done in it for long, and a command would
        // then start an empty one.
        self.refresh().await;

        if !self.is_open() {
            return Err("No page is open. Open one with browser_open first.".to_owned());
        }

        self.send(&command).await
    }

    /// Makes the page `width` by `height`.
    async fn resize(&self, width: u32, height: u32) {
        let _running = self.ready.lock().await;

        if self.is_open()
            && let Err(error) = self
                .send(&json!([
                    "set",
                    "viewport",
                    width.to_string(),
                    height.to_string()
                ]))
                .await
        {
            log::debug!("resizing a browser: {error}");
        }
    }

    /// Waits until the user does not have the browser and no command runs.
    async fn turn(&self) -> tokio::sync::MutexGuard<'_, bool> {
        let mut state = self.state.subscribe();

        loop {
            // The sender lives as long as `self`.
            let _ = state.wait_for(|state| state.holds == 0).await;
            let ready = self.ready.lock().await;

            if self.state.borrow().holds == 0 {
                return ready;
            }
        }
    }

    /// Reads whether Chrome runs and where its pictures come from.
    async fn refresh(&self) {
        let port = match self.send(&json!(["stream", "status"])).await {
            Ok(said) if said["connected"] == true => {
                said["port"].as_u64().and_then(|port| port.try_into().ok())
            }
            Ok(_) => None,
            Err(error) => {
                log::warn!("a browser did not say how it is: {error}");
                None
            }
        };
        self.set_port(port);
    }

    fn set_port(&self, port: Option<u16>) {
        self.state.send_if_modified(|state| {
            let changed = state.port != port;
            state.port = port;
            changed
        });
    }

    /// The pictures of `port` ended: Chrome closed, unless it moved since.
    fn ended(&self, port: u16) {
        self.state.send_if_modified(|state| {
            let ended = state.port == Some(port);

            if ended {
                state.port = None;
            }

            ended
        });
    }

    /// Runs one command. It goes in on stdin, as other processes can read
    /// the arguments of one, and typed text is among them.
    async fn send(&self, command: &Value) -> Result<Value, String> {
        let mut process = Command::new(&self.program);
        process
            .args(["batch", "--json"])
            .env_clear()
            .envs(server_shell::command_env())
            .env("AGENT_BROWSER_ENGINE", "chrome")
            .env("AGENT_BROWSER_SESSION", &self.session)
            .env("AGENT_BROWSER_PROFILE", &self.profile)
            .env(
                "AGENT_BROWSER_IDLE_TIMEOUT_MS",
                IDLE.as_millis().to_string(),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        let running = async {
            let mut child = process.spawn()?;

            if let Some(mut stdin) = child.stdin.take() {
                stdin
                    .write_all(json!([command]).to_string().as_bytes())
                    .await?;
            }

            child.wait_with_output().await
        };
        let output = timeout(COMMAND, running)
            .await
            .map_err(|_| {
                format!(
                    "The browser did not answer in {} seconds.",
                    COMMAND.as_secs()
                )
            })?
            .map_err(|e| format!("The browser could not run: {e}"))?;

        answer(&output.stdout)
    }
}

/// What `agent-browser batch` says of its one command.
fn answer(output: &[u8]) -> Result<Value, String> {
    let mut said: Vec<Value> = serde_json::from_slice(output)
        .map_err(|_| "The browser did not start or gave no answer.".to_owned())?;
    let mut said = said.pop().ok_or("The browser gave no answer.")?;

    if said["success"] == true {
        return Ok(said["result"].take());
    }

    Err(said["error"]
        .as_str()
        .unwrap_or("The browser could not do it.")
        .to_owned())
}

/// Makes the folder `profile`, which only this server's user may open.
async fn make_private(profile: &Path) -> Result<(), String> {
    tokio::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(profile)
        .await
        .map_err(|e| format!("The browser's profile could not be made: {e}"))
}

/// Removes the locks a Chrome that was killed left in `profile`.
async fn clear_locks(profile: &Path) -> Result<(), String> {
    for lock in LOCKS {
        match tokio::fs::remove_file(profile.join(lock)).await {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(format!("The browser's profile is locked: {e}")),
        }
    }

    Ok(())
}

/// The user has the browser until this drops.
pub(crate) struct Hold(Arc<Browser>);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.state.send_modify(|state| state.holds -= 1);
    }
}

#[cfg(test)]
#[path = "../tests/browser.rs"]
mod tests;
