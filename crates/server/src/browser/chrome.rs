//! A user's Chrome: one process with their sign-ins, in which every chat has
//! its own page ([`Browser`]). It runs while a page is open.

use super::{
    Browser, BrowserHost, Endpoint, Page, STEALTH, agent_browser, end_program, end_session,
};
use futures::{FutureExt, SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use thingy_proto::owner::Owner;
use tokio::task::JoinHandle;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use uuid::Uuid;

/// What Chrome leaves in a profile it did not close, which stops the next start.
pub(super) const LOCKS: [&str; 3] = ["SingletonLock", "SingletonCookie", "SingletonSocket"];
/// Chrome draws every page at double size, so its live pictures are sharp. The
/// pages do not notice. The screen is a common size, as sites take the tiny one of
/// a Chrome without a window for a bot.
const ARGS: &str = "--force-device-scale-factor=2\n--screen-info={3840x2160 devicePixelRatio=2}";
/// Where Chrome says how to reach it: a port, then the path of its socket.
const ADDRESS: &str = "DevToolsActivePort";

pub(super) struct Chrome {
    pub(super) program: PathBuf,
    pub(super) profile: PathBuf,
    /// How long its pages may take to answer.
    pub(super) patience: Duration,
    /// The `agent-browser` session that started it. Its pages' names start with it.
    pub(super) session: String,
    kitesurf: Arc<AtomicBool>,
    running: Owner<Option<Running>>,
    /// The pages of the chats, those someone uses.
    chats: Mutex<HashMap<String, Weak<Browser>>>,
}

struct Running {
    port: String,
    /// The sessions with a page open. Chrome closes with the last.
    pages: HashSet<String>,
    following: JoinHandle<()>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.following.abort();
    }
}

impl Chrome {
    pub(super) fn new(host: &BrowserHost, user: &str, kitesurf: Arc<AtomicBool>) -> Self {
        // An id may hold what a session or a folder name cannot.
        let name = &blake3::hash(user.as_bytes()).to_hex()[..16];

        Self {
            program: host.program.clone(),
            profile: host.root.join(name),
            patience: host.patience,
            session: format!("thingy-{name}"),
            kitesurf,
            running: Owner::new(),
            chats: Mutex::default(),
        }
    }

    pub(super) fn uses_kitesurf(&self) -> bool {
        self.kitesurf.load(Ordering::Acquire)
    }

    pub(super) async fn close_all(&self) {
        for page in self.pages() {
            page.close_open().await;
        }
    }

    /// The page of `chat`, which may not be open.
    pub(super) fn page(self: &Arc<Self>, chat: &str) -> Arc<Browser> {
        let mut chats = crate::lock(&self.chats);

        if let Some(page) = chats.get(chat).and_then(Weak::upgrade) {
            return page;
        }

        chats.retain(|_, page| page.strong_count() > 0);
        let page = Arc::new(Browser::new(self.clone()));
        chats.insert(chat.to_owned(), Arc::downgrade(&page));
        page
    }

    fn pages(&self) -> Vec<Arc<Browser>> {
        crate::lock(&self.chats)
            .values()
            .filter_map(Weak::upgrade)
            .collect()
    }

    /// Counts a new page as open, starting Chrome when it is not running.
    pub(super) async fn join(self: &Arc<Self>) -> Result<Page, String> {
        if self.uses_kitesurf() {
            return Ok(Page {
                session: format!("{}-{}", self.session, Uuid::new_v4().simple()),
                endpoint: Endpoint::Kitesurf,
                _watched: None,
            });
        }

        let this = self.clone();
        self.running
            .run(move |running| async move { this.join_in(running).await }.boxed())
            .await
    }

    async fn join_in(self: &Arc<Self>, running: &mut Option<Running>) -> Result<Page, String> {
        if running.is_some() && !self.alive().await {
            *running = None;
        }

        if running.is_none() {
            *running = Some(self.start().await?);
        }

        let running = running.as_mut().ok_or("The browser did not start.")?;
        let session = format!("{}-{}", self.session, Uuid::new_v4().simple());
        running.pages.insert(session.clone());
        Ok(Page {
            session,
            endpoint: Endpoint::Chrome(running.port.clone()),
            _watched: None,
        })
    }

    /// The page of `session` closed, and Chrome with it when it was the last.
    pub(super) async fn leave(self: &Arc<Self>, session: String) {
        let this = self.clone();
        self.running
            .run(move |running| async move { this.leave_in(running, &session).await }.boxed())
            .await
    }

    async fn leave_in(&self, running: &mut Option<Running>, session: &str) {
        let Some(now) = running.as_mut() else {
            return;
        };
        now.pages.remove(session);

        if now.pages.is_empty() {
            *running = None;

            if let Err(error) = self.send(&json!(["close"])).await {
                log::debug!("closing a browser: {error}");
            }
        }
    }

    /// Ends the Chrome on `port`, which answers nothing. The sign-ins stay in its profile.
    pub(super) async fn end(self: &Arc<Self>, port: String) {
        let this = self.clone();
        self.running
            .run(move |running| async move { this.end_in(running, &port).await }.boxed())
            .await
    }

    async fn end_in(&self, running: &mut Option<Running>, port: &str) {
        // Another chat's page may have ended it, and a new one runs.
        if running.as_ref().is_none_or(|now| now.port != port) {
            return;
        }

        *running = None;
        end_session(&self.session).await;

        end_program(&format!("--user-data-dir={}", self.profile.display())).await;
    }

    async fn alive(&self) -> bool {
        self.send(&json!(["stream", "status"]))
            .await
            .is_ok_and(|said| said["connected"] == true)
    }

    async fn start(self: &Arc<Self>) -> Result<Running, String> {
        // One left by a server that stopped would keep the profile.
        let _ = self.send(&json!(["close"])).await;
        make_private(&self.profile).await?;
        clear_locks(&self.profile).await?;
        self.send(&json!(["open", "about:blank"])).await?;

        let address = tokio::fs::read_to_string(self.profile.join(ADDRESS))
            .await
            .map_err(|e| format!("The browser did not say where it is: {e}"))?;
        let (port, path) = address
            .trim()
            .split_once('\n')
            .ok_or("The browser did not say where it is.")?;

        Ok(Running {
            port: port.to_owned(),
            pages: HashSet::new(),
            following: tokio::spawn(follow(
                Arc::downgrade(self),
                format!("ws://127.0.0.1:{port}{path}"),
            )),
        })
    }

    async fn send(&self, command: &serde_json::Value) -> Result<serde_json::Value, String> {
        let profile = self.profile.as_os_str();
        agent_browser(
            &self.program,
            &self.session,
            &[
                ("AGENT_BROWSER_PROFILE", profile),
                ("AGENT_BROWSER_ARGS", OsStr::new(ARGS)),
                (STEALTH, OsStr::new("1")),
            ],
            command,
        )
        .await
    }
}

/// What Chrome says of its tabs.
#[derive(Deserialize)]
#[serde(tag = "method", content = "params")]
enum Said {
    #[serde(rename = "Target.targetCreated", rename_all = "camelCase")]
    Created { target_info: Target },
    #[serde(rename = "Target.targetDestroyed", rename_all = "camelCase")]
    Destroyed { target_id: String },
    #[serde(rename = "Target.targetCrashed", rename_all = "camelCase")]
    Crashed { target_id: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    target_id: String,
    r#type: String,
    opener_id: Option<String>,
}

/// Follows the tabs of the Chrome at `address`: one a page opens, such as a
/// sign-in window, shows in its chat until it closes. It ends when Chrome dies,
/// and is stopped before Chrome is closed.
async fn follow(chrome: Weak<Chrome>, address: String) {
    let ask =
        json!({ "id": 1, "method": "Target.setDiscoverTargets", "params": { "discover": true } });
    let mut tabs = match connect_async(address).await {
        Ok((tabs, _)) => tabs,
        Err(error) => {
            log::warn!("a browser's new tabs are not followed: {error}");
            return;
        }
    };

    if tabs.send(Message::text(ask.to_string())).await.is_err() {
        return;
    }

    while let Some(Ok(message)) = tabs.next().await {
        let Message::Text(text) = message else {
            continue;
        };
        let Ok(said) = serde_json::from_str::<Said>(&text) else {
            continue;
        };
        let Some(chrome) = chrome.upgrade() else {
            return;
        };

        for page in chrome.pages() {
            let changed = match &said {
                Said::Created { target_info: tab } => {
                    tab.r#type == "page"
                        && tab
                            .opener_id
                            .as_ref()
                            .is_some_and(|opener| page.tab_opened(&tab.target_id, opener))
                }
                Said::Destroyed { target_id } => page.tab_closed(target_id),
                Said::Crashed { target_id } => {
                    if page.shows(target_id) {
                        tokio::spawn(page.clone().crashed());
                    }
                    false
                }
            };

            if changed {
                // It waits for the command that runs, and other chats' tabs do not.
                tokio::spawn(async move { page.show_last_tab().await });
            }
        }
    }

    let Some(chrome) = chrome.upgrade() else {
        return;
    };

    for page in chrome.pages() {
        tokio::spawn(page.crashed());
    }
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
