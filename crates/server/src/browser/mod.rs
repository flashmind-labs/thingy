//! The browser agents use on the server: one Chrome for each user, run by
//! `agent-browser`, with its sign-ins kept on the data volume, and in it a
//! page of its own for each chat ([`Browser`]).
//!
//! The user can watch a chat's page and take it over ([`watch`]). While they
//! have it ([`Hold`]), the agent's commands wait, so it reads nothing of a sign-in.

mod chrome;
mod stream;

pub(crate) use stream::watch;

use crate::{protocol::BrowserField, tools::server_shell};
use chrome::Chrome;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    process::Command,
    sync::{Mutex as AsyncMutex, MutexGuard, Notify, watch as channel},
    time::{Instant, sleep_until, timeout},
};

/// Where the sign-ins are kept, a folder for each user.
const ROOT: &str = "/data/browser";
/// A page closes after this long with nothing done in it, and Chrome with the
/// last, which frees their memory.
const IDLE: Duration = Duration::from_secs(15 * 60);
/// How long one command may take.
const COMMAND: Duration = Duration::from_secs(60);
/// The most pixels a live picture has each way, and its quality as a JPEG:
/// sharp on a phone, at about the size of a plain one.
const PICTURE_SIDE: &str = "1600";
const PICTURE_QUALITY: &str = "55";
/// Says what kind of field the page's focus is in, also inside a frame of the
/// same site. One of another site cannot be read.
const FIELD: &str = r#"(() => {
    let at = document.activeElement;
    try {
        for (let next = at; next; next = at.shadowRoot?.activeElement ?? at.contentDocument?.activeElement) at = next;
    } catch {}
    if (!at || at.disabled || at.readOnly) return "none";
    if (at.tagName === "INPUT") {
        if (at.type === "password") return "password";
        return ["button", "checkbox", "color", "file", "hidden", "image", "radio", "range", "reset", "submit"].includes(at.type) ? "none" : "text";
    }
    return at.tagName === "TEXTAREA" || at.isContentEditable ? "text" : "none";
})()"#;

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
    users: Mutex<HashMap<String, Arc<Chrome>>>,
}

impl Browsers {
    pub(crate) fn new(host: Option<BrowserHost>) -> Self {
        Self {
            host,
            users: Mutex::default(),
        }
    }

    /// The page of `user`'s `chat`, `None` when this server has no browser.
    pub(crate) fn of(&self, user: &str, chat: &str) -> Option<Arc<Browser>> {
        let host = self.host.as_ref()?;
        let mut users = crate::lock(&self.users);
        let chrome = users
            .entry(user.to_owned())
            .or_insert_with(|| Arc::new(Chrome::new(host, user)));
        Some(chrome.page(chat))
    }
}

/// Where a page is, for those who watch it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct State {
    /// The port its live pictures come from, while it is open.
    port: Option<u16>,
    /// How many hold it for the user.
    holds: usize,
}

/// A page that is open.
struct Page {
    /// Its `agent-browser` session, new each time: one stays bound to its first tab.
    session: String,
    /// The port of the Chrome it is in.
    port: String,
}

/// A chat's page in its user's Chrome.
pub(crate) struct Browser {
    chrome: Arc<Chrome>,
    /// The page, while it is open. Held while a command runs.
    open: AsyncMutex<Option<Page>>,
    /// Its tabs, by Chrome's ids: the first, and those opened from it. The last shows.
    tabs: Mutex<Vec<String>>,
    state: channel::Sender<State>,
    used: Mutex<Instant>,
    handed_back: Notify,
}

type Open<'a> = MutexGuard<'a, Option<Page>>;

impl Browser {
    fn new(chrome: Arc<Chrome>) -> Self {
        Self {
            chrome,
            open: AsyncMutex::default(),
            tabs: Mutex::default(),
            state: channel::Sender::default(),
            used: Mutex::new(Instant::now()),
            handed_back: Notify::new(),
        }
    }

    /// Takes the page for the user until the hold drops. A command that
    /// runs now still ends; no other starts.
    fn hold(self: &Arc<Self>) -> Hold {
        self.state.send_modify(|state| state.holds += 1);
        Hold(self.clone())
    }

    /// Takes the page for the user to sign in, once no command runs;
    /// `None` when none is open.
    pub(crate) async fn hold_open(self: &Arc<Self>) -> Option<Hold> {
        let mut open = self.turn().await;
        self.refresh(&mut open).await;
        open.is_some().then(|| self.hold())
    }

    /// Resolves when the user hands the page back from the panel.
    pub(crate) async fn handed_back(&self) {
        self.handed_back.notified().await
    }

    /// Something was done in it, so it stays open.
    fn touch(&self) {
        *crate::lock(&self.used) = Instant::now();
    }

    fn last_used(&self) -> Instant {
        *crate::lock(&self.used)
    }

    /// Opens `url`, starting Chrome when it is not running.
    pub(crate) async fn open(self: &Arc<Self>, url: &str) -> Result<(), String> {
        let mut open = self.turn().await;
        self.refresh(&mut open).await;

        if let Some(page) = open.as_ref() {
            return self.send(page, &json!(["open", url])).await.map(drop);
        }

        let page = open.insert(self.chrome.join().await?);
        // The first page of a session gets a tab of its own.
        let opened = self.send(page, &json!(["open", url])).await;

        if let Some(tab) = self.shown_tab(page).await {
            *crate::lock(&self.tabs) = vec![tab];
            // Chrome draws nothing in a tab behind another chat's.
            self.keep_live(page).await;
        }

        // A page that failed to load is still open, to watch.
        self.refresh(&mut open).await;

        if open.is_some() {
            tokio::spawn(self.clone().close_when_idle());
        }

        opened.map(drop)
    }

    /// Runs one `agent-browser` command on the open page: its name and
    /// arguments. Returns what it says.
    pub(crate) async fn command(&self, command: Value) -> Result<Value, String> {
        let mut open = self.turn().await;
        self.refresh(&mut open).await;

        match open.as_ref() {
            Some(page) => self.send(page, &command).await,
            None => Err("No page is open. Open one with browser_open first.".to_owned()),
        }
    }

    /// Makes the page `width` by `height`.
    async fn resize(&self, width: u32, height: u32) {
        let open = self.open.lock().await;
        let size = json!(["set", "viewport", width.to_string(), height.to_string()]);

        if let Some(page) = open.as_ref()
            && let Err(error) = self.send(page, &size).await
        {
            log::debug!("resizing a browser: {error}");
        }
    }

    /// What the user would type into.
    pub(crate) async fn field(&self) -> BrowserField {
        let open = self.open.lock().await;
        let Some(page) = open.as_ref() else {
            return BrowserField::None {};
        };

        match self.send(page, &json!(["eval", FIELD])).await {
            Ok(said) => match said["result"].as_str() {
                Some("text") => BrowserField::Text {},
                Some("password") => BrowserField::Password {},
                _ => BrowserField::None {},
            },
            Err(error) => {
                log::debug!("asking a browser for its field: {error}");
                BrowserField::None {}
            }
        }
    }

    /// Waits until the user does not have the page and no command runs.
    async fn turn(&self) -> Open<'_> {
        let mut state = self.state.subscribe();

        loop {
            // The sender lives as long as `self`.
            let _ = state.wait_for(|state| state.holds == 0).await;
            let open = self.open.lock().await;

            if self.state.borrow().holds == 0 {
                self.touch();
                return open;
            }
        }
    }

    /// Reads whether the page is still open and where its pictures come from.
    async fn refresh(&self, open: &mut Open<'_>) {
        let Some(page) = open.as_ref() else {
            return;
        };

        let port = match self.send(page, &json!(["stream", "status"])).await {
            Ok(said) if said["connected"] == true => {
                said["port"].as_u64().and_then(|port| port.try_into().ok())
            }
            Ok(_) => None,
            Err(error) => {
                log::warn!("a browser did not say how it is: {error}");
                None
            }
        };

        if port.is_none() {
            self.gone(open).await;
        }

        self.set_port(port);
    }

    /// The page is closed, and Chrome closes when it was the last.
    async fn gone(&self, open: &mut Open<'_>) {
        crate::lock(&self.tabs).clear();

        if let Some(page) = open.take() {
            self.chrome.leave(&page.session).await;
        }

        self.set_port(None);
    }

    /// Closes the page once nothing was done in it for `IDLE`.
    async fn close_when_idle(self: Arc<Self>) {
        loop {
            sleep_until(self.last_used() + IDLE).await;
            let mut open = self.open.lock().await;

            if open.is_none() {
                return;
            }

            if self.last_used().elapsed() >= IDLE {
                self.close(&mut open).await;
                return;
            }
        }
    }

    async fn close(&self, open: &mut Open<'_>) {
        let Some(page) = open.as_ref() else {
            return;
        };
        // Taken first, as closing one makes the one before it show.
        let tabs = std::mem::take(&mut *crate::lock(&self.tabs));

        for tab in tabs.iter().rev() {
            if let Err(error) = self.send(page, &json!(["tab", "close", tab])).await {
                log::debug!("closing a browser's tab: {error}");
            }
        }

        let _ = self.send(page, &json!(["close"])).await;
        self.gone(open).await;
    }

    /// Chrome opened `tab` from the page of `opener`; true when that is one of these.
    fn tab_opened(&self, tab: &str, opener: &str) -> bool {
        let mut tabs = crate::lock(&self.tabs);
        let ours = tabs.iter().any(|tab| tab == opener);

        if ours {
            tabs.push(tab.to_owned());
        }

        ours
    }

    /// Chrome closed `tab`; true when it was one of these.
    fn tab_closed(&self, tab: &str) -> bool {
        let mut tabs = crate::lock(&self.tabs);
        let before = tabs.len();
        tabs.retain(|open| open != tab);
        tabs.len() < before
    }

    /// Shows the last of its tabs, once the command that runs is done.
    async fn show_last_tab(&self) {
        let mut open = self.open.lock().await;

        let last = crate::lock(&self.tabs).last().cloned();
        let Some(tab) = last else {
            self.close(&mut open).await;
            return;
        };
        let Some(page) = open.as_ref() else {
            return;
        };

        if let Err(error) = self.send(page, &json!(["tab", tab])).await {
            log::debug!("showing a browser's tab: {error}");
            return;
        }

        self.keep_live(page).await;
    }

    async fn keep_live(&self, page: &Page) {
        if let Err(error) = self.send(page, &json!(["tab", "keep", "live"])).await {
            log::warn!("a browser's page may stand still: {error}");
        }
    }

    /// Chrome's id of the tab that shows.
    async fn shown_tab(&self, page: &Page) -> Option<String> {
        let said = self.send(page, &json!(["tab", "list"])).await.ok()?;
        let shown = said["tabs"]
            .as_array()?
            .iter()
            .find(|tab| tab["active"] == true)?;
        shown["targetId"].as_str().map(str::to_owned)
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

    /// Runs one command on `page`, and on no other chat's.
    async fn send(&self, page: &Page, command: &Value) -> Result<Value, String> {
        let settings = [
            ("AGENT_BROWSER_CDP", OsStr::new(&page.port)),
            ("AGENT_BROWSER_PIN_TAB", OsStr::new("1")),
            ("AGENT_BROWSER_STREAM_MAX_WIDTH", OsStr::new(PICTURE_SIDE)),
            ("AGENT_BROWSER_STREAM_MAX_HEIGHT", OsStr::new(PICTURE_SIDE)),
            ("AGENT_BROWSER_STREAM_QUALITY", OsStr::new(PICTURE_QUALITY)),
        ];
        agent_browser(&self.chrome.program, &page.session, &settings, command).await
    }
}

/// Runs one `agent-browser` command in `session`. It goes in on stdin, as
/// other processes can read the arguments of one, and typed text is among them.
async fn agent_browser(
    program: &Path,
    session: &str,
    settings: &[(&str, &OsStr)],
    command: &Value,
) -> Result<Value, String> {
    let mut process = Command::new(program);
    process
        .args(["batch", "--json"])
        .env_clear()
        .envs(server_shell::command_env())
        .env("AGENT_BROWSER_ENGINE", "chrome")
        .env("AGENT_BROWSER_SESSION", session)
        // The server closes what is idle.
        .env("AGENT_BROWSER_IDLE_TIMEOUT_MS", "0")
        .envs(settings.iter().copied())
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
