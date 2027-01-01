//! The browser agents use on the server: one Chrome for each user, run by
//! `agent-browser`, with its sign-ins kept on the data volume, and in it a
//! page of its own for each chat ([`Browser`]).
//!
//! The user can watch a chat's page and take it over ([`watch`]). While they
//! have it ([`Hold`]), the agent's commands wait, so it reads nothing of a sign-in.
//!
//! A page that stops responding takes its `agent-browser` with it, which then
//! answers nothing, not even to close. So the server asks Chrome itself how a
//! page is ([`devtools`]), and closes a stuck one there.

mod chrome;
mod devtools;
mod stream;

pub(crate) use stream::{Shows, watch};

use crate::{
    protocol::{BrowserField, BrowserPageAct},
    tools::server_shell,
};
use chrome::Chrome;
use futures::{FutureExt, future::BoxFuture};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use thingy_proto::owner::Owner;
use tokio::{
    io::AsyncWriteExt,
    process::Command,
    sync::{Notify, watch as channel},
    time::{Instant, sleep, timeout},
};
use tokio_util::task::AbortOnDropHandle;

/// Where the sign-ins are kept, a folder for each user.
const ROOT: &str = "/data/browser";
/// Where the container keeps `agent-browser`, off `PATH`.
const PROGRAM: &str = "/usr/libexec/thingy/agent-browser";
/// Kitesurf's remote CDP endpoint.
pub(crate) const KITESURF_CDP: &str = "wss://kitesurf.dev/devtools/browser";
/// A page closes after this long with nothing done in it, and Chrome with the
/// last, which frees their memory.
const IDLE: Duration = Duration::from_secs(15 * 60);
/// How long one command may take.
const COMMAND: Duration = Duration::from_secs(60);
/// How long a page may take to answer before it counts as stuck.
const PATIENCE: Duration = Duration::from_secs(15);
/// A page that crashes again this soon after it was brought back stays closed.
const CRASHED_AGAIN: Duration = Duration::from_secs(60);
/// How long `agent-browser` may take to dismiss a dialog; a stuck one never does.
const DIALOG: Duration = Duration::from_secs(5);
const STUCK: &str = "The page stopped responding, so it was closed. Open it again with \
                     browser_open, or go on without it.";
/// The most pixels a live picture has each way, and its quality as a JPEG:
/// sharp on a phone, at about the size of a plain one.
const PICTURE_SIDE: &str = "1600";
const PICTURE_QUALITY: &str = "55";
/// Sites see a session that listens to a page's console, which this stops. The
/// session that starts Chrome needs it too, as it joins the pop-ups pages open.
const STEALTH: &str = "AGENT_BROWSER_STEALTH_ATTACH";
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

/// Says what has the page's focus, such as `button "Save"`, also inside a frame of the same
/// site; `null` when it is nothing, or cannot be read.
const FOCUS: &str = r#"(() => {
    let at = document.activeElement;
    try {
        for (let next = at; next; next = at.shadowRoot?.activeElement ?? at.contentDocument?.activeElement) at = next;
    } catch {}
    if (!at || ["BODY", "HTML", "IFRAME", "FRAME"].includes(at.tagName)) return null;
    const presses = at.tagName === "INPUT" && ["button", "submit", "reset"].includes(at.type);
    const role = at.getAttribute("role") || at.tagName.toLowerCase();
    const field = at.tagName === "TEXTAREA" || at.isContentEditable;
    const name = at.getAttribute("aria-label") || at.labels?.[0]?.innerText
        || (presses ? at.value : field ? "" : at.innerText)
        || at.getAttribute("placeholder") || at.getAttribute("title") || at.getAttribute("name") || "";
    const words = String(name).replace(/\s+/g, " ").trim();
    return words ? `${role} "${words}"` : role;
})()"#;

/// How this server runs browsers.
#[derive(Clone, Debug)]
pub struct BrowserHost {
    /// The `agent-browser` program.
    pub program: PathBuf,
    /// Where the profiles are kept.
    pub root: PathBuf,
    /// How long a page may take to answer before it counts as stuck.
    pub patience: Duration,
}

impl BrowserHost {
    /// The browser of this server; `None` outside its container.
    pub(crate) fn find() -> Option<Self> {
        server_shell::available().then(|| {
            let program = match Path::new(PROGRAM).is_file() {
                true => PathBuf::from(PROGRAM),
                false => PathBuf::from("agent-browser"),
            };

            Self {
                program,
                root: ROOT.into(),
                patience: PATIENCE,
            }
        })
    }
}

/// Every user's browser.
pub(crate) struct Browsers {
    host: Option<BrowserHost>,
    kitesurf: Arc<AtomicBool>,
    users: Mutex<HashMap<String, Arc<Chrome>>>,
}

impl Browsers {
    pub(crate) fn new(host: Option<BrowserHost>) -> Self {
        Self {
            host,
            kitesurf: Arc::default(),
            users: Mutex::default(),
        }
    }

    pub(crate) fn available(&self) -> bool {
        self.host.is_some()
    }

    pub(crate) fn uses_kitesurf(&self) -> bool {
        self.kitesurf.load(Ordering::Acquire)
    }

    pub(crate) fn init_kitesurf(&self, on: bool) {
        self.kitesurf.store(on, Ordering::Release);
    }

    pub(crate) async fn set_kitesurf(&self, on: bool) {
        if self.kitesurf.swap(on, Ordering::AcqRel) == on {
            return;
        }

        let chromes: Vec<Arc<Chrome>> = crate::lock(&self.users).values().cloned().collect();

        for chrome in chromes {
            chrome.close_all().await;
        }
    }

    /// The page of `user`'s `chat`, `None` when this server has no browser. Members get none:
    /// see [`crate::app::App::browser_of`].
    pub(crate) fn of(&self, user: &str, chat: &str) -> Option<Arc<Browser>> {
        let host = self.host.as_ref()?;
        let mut users = crate::lock(&self.users);
        let chrome = users
            .entry(user.to_owned())
            .or_insert_with(|| Arc::new(Chrome::new(host, user, self.kitesurf.clone())));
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
    /// Why it closes now, which stops the command that runs in it.
    ending: Option<Ending>,
    /// Whether the last one closed because it was stuck.
    stuck: bool,
}

/// Why a page closes before its command is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    Stuck,
    ByUser,
}

impl Ending {
    /// What the agent is told.
    fn why(self) -> &'static str {
        match self {
            Self::Stuck => STUCK,
            Self::ByUser => "The user closed the page.",
        }
    }
}

/// Where an open page runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Endpoint {
    /// The user's local Chrome on `port`.
    Chrome(String),
    /// Kitesurf over CDP (`KITESURF_CDP`).
    Kitesurf,
}

impl Endpoint {
    fn cdp(&self) -> &str {
        match self {
            Self::Chrome(port) => port,
            Self::Kitesurf => KITESURF_CDP,
        }
    }

    fn chrome_port(&self) -> Option<&str> {
        match self {
            Self::Chrome(port) => Some(port),
            Self::Kitesurf => None,
        }
    }

    fn is_kitesurf(&self) -> bool {
        matches!(self, Self::Kitesurf)
    }
}

/// A page that is open.
struct Page {
    /// Its `agent-browser` session, new each time: one stays bound to its first tab.
    session: String,
    /// Where the browser it is in runs.
    endpoint: Endpoint,
    /// Closes it when it is stuck or idle.
    _watched: Option<AbortOnDropHandle<()>>,
}

/// A chat's page in its user's Chrome.
pub(crate) struct Browser {
    chrome: Arc<Chrome>,
    /// The page, while it is open. Its commands run one at a time.
    open: Owner<Option<Page>>,
    /// Read and changed also while a command runs.
    record: Mutex<Record>,
    /// Held by each app that shows the user what the page asks.
    askers: Arc<()>,
    state: channel::Sender<State>,
    handed_back: Notify,
}

/// What is known of a chat's page beside what `agent-browser` says.
struct Record {
    /// Its tabs, by Chrome's ids: the first, and those opened from it. The last shows.
    tabs: Vec<String>,
    /// The address last opened or last seen, to open it again.
    address: Option<String>,
    /// When it was last brought back after a crash.
    brought_back: Option<Instant>,
    used: Instant,
}

impl Browser {
    fn new(chrome: Arc<Chrome>) -> Self {
        Self {
            chrome,
            open: Owner::new(),
            record: Mutex::new(Record {
                tabs: Vec::new(),
                address: None,
                brought_back: None,
                used: Instant::now(),
            }),
            askers: Arc::default(),
            state: channel::Sender::default(),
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
        self.in_turn(|this, open| {
            async move {
                this.refresh(open).await;
                open.is_some().then(|| this.hold())
            }
            .boxed()
        })
        .await
    }

    /// Resolves when the user hands the page back from the panel.
    pub(crate) async fn handed_back(&self) {
        self.handed_back.notified().await
    }

    fn record(&self) -> std::sync::MutexGuard<'_, Record> {
        crate::lock(&self.record)
    }

    /// Something was done in it, so it stays open.
    fn touch(&self) {
        self.record().used = Instant::now();
    }

    fn last_used(&self) -> Instant {
        self.record().used
    }

    /// Opens `url`, starting Chrome when it is not running.
    pub(crate) async fn open(self: &Arc<Self>, url: &str) -> Result<(), String> {
        let url = url.to_owned();
        self.in_turn(|this, open| async move { this.open_in(open, &url).await }.boxed())
            .await
    }

    async fn open_in(self: &Arc<Self>, open: &mut Option<Page>, url: &str) -> Result<(), String> {
        self.refresh(open).await;
        self.record().address = Some(url.to_owned());

        if let Some(page) = open.as_ref() {
            if page.endpoint.is_kitesurf() == self.chrome.uses_kitesurf() {
                return self.send(page, &json!(["open", url])).await.map(drop);
            }

            self.close(open).await;
        }

        let page = open.insert(self.chrome.join().await?);

        if page.endpoint.is_kitesurf() {
            let watching = tokio::spawn(self.clone().look_after(Page {
                session: page.session.clone(),
                endpoint: page.endpoint.clone(),
                _watched: None,
            }));
            page._watched = Some(AbortOnDropHandle::new(watching));
            let opened = self.send(page, &json!(["open", url])).await;

            if let Some(tab) = self.shown_tab(page).await {
                self.record().tabs = vec![tab];
                self.keep_live(page).await;
            }

            self.refresh(open).await;
            return opened.map(drop);
        }

        // The first page of a session gets a tab of its own. It is empty, so the
        // tab is known and watched before `url` can hang it.
        let _ = self.send(page, &json!(["open", "about:blank"])).await;

        if let Some(tab) = self.shown_tab(page).await {
            self.record().tabs = vec![tab];
            // Chrome draws nothing in a tab behind another chat's.
            self.keep_live(page).await;
        }

        let watching = tokio::spawn(self.clone().look_after(Page {
            session: page.session.clone(),
            endpoint: page.endpoint.clone(),
            _watched: None,
        }));
        page._watched = Some(AbortOnDropHandle::new(watching));
        let opened = self.send(page, &json!(["open", url])).await;

        // A page that failed to load is still open, to watch.
        self.refresh(open).await;
        opened.map(drop)
    }

    pub(super) async fn close_open(self: &Arc<Self>) {
        self.with_page(|this, open| async move { this.close(open).await }.boxed())
            .await;
    }

    /// Those who watch it see it at `url`.
    fn seen_at(&self, url: &str) {
        if url.starts_with("http") {
            self.record().address = Some(url.to_owned());
        }
    }

    /// The page crashed, alone or with its Chrome. `agent-browser` does not say:
    /// its pictures only stop. The page opens again for those who watch it, and
    /// stays closed as a stuck one when it crashes again at once.
    fn crashed(self: Arc<Self>) -> BoxFuture<'static, ()> {
        // Boxed, as opening a page starts what calls this.
        async move {
            if self.state.borrow().port.is_none() {
                return;
            }

            log::warn!("a browser's page crashed");
            self.clone().end(Ending::Stuck).await;

            if self.state.receiver_count() > 0
                && self.may_bring_back()
                && let Err(error) = self.use_page(BrowserPageAct::Reopen {}).await
            {
                log::warn!("a crashed page did not open again: {error}");
            }
        }
        .boxed()
    }

    /// Whether a crash may be mended now, which counts as one.
    fn may_bring_back(&self) -> bool {
        let mut record = self.record();
        let may = record
            .brought_back
            .is_none_or(|last| last.elapsed() >= CRASHED_AGAIN);

        if may {
            record.brought_back = Some(Instant::now());
        }

        may
    }

    /// What the page asks in a box that blocks it.
    async fn dialog(self: &Arc<Self>) -> Option<String> {
        let status = json!(["dialog", "status"]);
        let said = self.tell_open(status).await?.ok()?;

        (said["hasDialog"] == true).then(|| said["message"].as_str().unwrap_or_default().to_owned())
    }

    /// Presses OK in the page's box, or Cancel.
    async fn answer_dialog(self: &Arc<Self>, accept: bool) {
        let answer = if accept { "accept" } else { "dismiss" };
        self.touch();

        if let Some(Err(error)) = self.tell_open(json!(["dialog", answer])).await {
            log::debug!("answering a page's box: {error}");
        }
    }

    /// Whether the page waits for the user to answer a box they see.
    async fn asks_user(self: &Arc<Self>) -> bool {
        let shown = self.state.borrow().holds > 0 && Arc::strong_count(&self.askers) > 1;
        shown && matches!(timeout(DIALOG, self.dialog()).await, Ok(Some(_)))
    }

    /// Does what the user asks with the page as a whole, also while they have it.
    pub(crate) async fn use_page(self: &Arc<Self>, act: BrowserPageAct) -> Result<(), String> {
        self.touch();

        match act {
            BrowserPageAct::Reload {} => {
                let reloaded = self.tell_open(json!(["reload"])).await;
                reloaded.map_or(Ok(()), |said| said.map(drop))
            }
            BrowserPageAct::Reopen {} => {
                self.with_page(|this, open| {
                    async move {
                        let address = this.record().address.clone();

                        match address {
                            // Someone may have opened one meanwhile.
                            Some(url) if open.is_none() => this.open_in(open, &url).await,
                            _ => Ok(()),
                        }
                    }
                    .boxed()
                })
                .await
            }
            BrowserPageAct::Close {} => {
                self.clone().end(Ending::ByUser).await;
                Ok(())
            }
        }
    }

    /// Runs one `agent-browser` command on the open page: its name and
    /// arguments. Returns what it says.
    pub(crate) async fn command(self: &Arc<Self>, command: Value) -> Result<Value, String> {
        self.in_turn(|this, open| {
            async move {
                this.refresh(open).await;

                match open.as_ref() {
                    Some(page) => this.send(page, &command).await,
                    None if this.state.borrow().stuck => Err(STUCK.to_owned()),
                    None => Err("No page is open. Open one with browser_open first.".to_owned()),
                }
            }
            .boxed()
        })
        .await
    }

    /// Makes the page `width` by `height`.
    async fn resize(self: &Arc<Self>, width: u32, height: u32) {
        let size = json!(["set", "viewport", width.to_string(), height.to_string()]);

        if let Some(Err(error)) = self.tell_open(size).await {
            log::debug!("resizing a browser: {error}");
        }
    }

    /// What has the page's focus; `None` when that is not known.
    pub(crate) async fn focus(self: &Arc<Self>) -> Result<Option<String>, String> {
        let said = self.command(json!(["eval", FOCUS])).await?;
        Ok(said["result"].as_str().map(str::to_owned))
    }

    /// What the user would type into.
    pub(crate) async fn field(self: &Arc<Self>) -> BrowserField {
        match self.tell_open(json!(["eval", FIELD])).await {
            None => BrowserField::None {},
            Some(Ok(said)) => match said["result"].as_str() {
                Some("text") => BrowserField::Text {},
                Some("password") => BrowserField::Password {},
                _ => BrowserField::None {},
            },
            Some(Err(error)) => {
                log::debug!("asking a browser for its field: {error}");
                BrowserField::None {}
            }
        }
    }

    /// Runs `job` with the page once no command runs, also while the user has it.
    async fn with_page<T, F>(self: &Arc<Self>, job: F) -> T
    where
        T: Send + 'static,
        F: for<'a> FnOnce(Arc<Self>, &'a mut Option<Page>) -> BoxFuture<'a, T> + Send + 'static,
    {
        let this = self.clone();
        self.open.run(move |open| job(this, open)).await
    }

    /// Runs `command` on the open page as `with_page` does; `None` when none is open.
    async fn tell_open(self: &Arc<Self>, command: Value) -> Option<Result<Value, String>> {
        self.with_page(|this, open| {
            async move {
                let page = open.as_ref()?;
                Some(this.send(page, &command).await)
            }
            .boxed()
        })
        .await
    }

    /// Runs `job` with the page once the user does not have it and no command runs.
    async fn in_turn<T, F>(self: &Arc<Self>, mut job: F) -> T
    where
        T: Send + 'static,
        F: for<'a> FnOnce(Arc<Self>, &'a mut Option<Page>) -> BoxFuture<'a, T> + Send + 'static,
    {
        let mut state = self.state.subscribe();

        loop {
            // The sender lives as long as `self`.
            let _ = state.wait_for(|state| state.holds == 0).await;
            let ran = self.with_page(|this, open| {
                async move {
                    // The user took it while this waited.
                    if this.state.borrow().holds > 0 {
                        return Err(job);
                    }

                    this.touch();
                    Ok(job(this, open).await)
                }
                .boxed()
            });

            match ran.await {
                Ok(done) => return done,
                Err(again) => job = again,
            }
        }
    }

    /// Reads whether the page is still open and where its pictures come from.
    async fn refresh(&self, open: &mut Option<Page>) {
        let Some(page) = open.as_ref() else {
            return;
        };

        let said = self.send(page, &json!(["stream", "status"])).await;

        // The one that ends it closes it.
        if self.state.borrow().ending.is_some() {
            return;
        }

        let port = match said {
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
            self.abandon(open).await;
        }

        self.set_port(port);
    }

    /// The page is closed, and Chrome closes when it was the last.
    async fn gone(&self, open: &mut Option<Page>) {
        self.record().tabs.clear();

        if let Some(page) = open.take()
            && !page.endpoint.is_kitesurf()
        {
            self.chrome.leave(page.session).await;
        }

        self.set_port(None);
    }

    /// Closes `page` once it is stuck, or nothing was done in it for `IDLE`.
    async fn look_after(self: Arc<Self>, page: Page) {
        let patience = self.chrome.patience;

        // This ends with the page, so what closes it runs on its own.
        loop {
            sleep(patience / 3).await;

            if self.last_used().elapsed() >= IDLE {
                tokio::spawn(self.clone().close_idle());
                // Someone may use it just before that.
                continue;
            }

            let tab = self.record().tabs.last().cloned();

            if let (Some(port), Some(tab)) = (page.endpoint.chrome_port(), tab)
                && !devtools::answers(port, &tab, patience).await
                && !self.asks_user().await
                && !self.dismiss_dialog(&page).await
            {
                log::warn!("a browser's page stopped responding");
                tokio::spawn(self.clone().end(Ending::Stuck));
                return;
            }
        }
    }

    /// Dismisses the dialog `page` waits in, which nobody sees; false when there is none.
    async fn dismiss_dialog(&self, page: &Page) -> bool {
        let dismiss = json!(["dialog", "dismiss"]);
        matches!(timeout(DIALOG, self.tell(page, &dismiss)).await, Ok(Ok(_)))
    }

    async fn close_idle(self: Arc<Self>) {
        self.with_page(|this, open| {
            async move {
                if this.last_used().elapsed() >= IDLE {
                    this.close(open).await;
                }
            }
            .boxed()
        })
        .await
    }

    /// Closes the page now, whatever runs in it.
    async fn end(self: Arc<Self>, why: Ending) {
        let first = self.state.send_if_modified(|state| {
            let first = state.ending.is_none();

            if first {
                state.port = None;
                state.ending = Some(why);
                state.stuck = why == Ending::Stuck;
            }

            first
        });

        // It ends already, and may open again before this one's turn.
        if !first {
            return;
        }

        self.with_page(|this, open| async move { this.abandon(open).await }.boxed())
            .await;
        self.state.send_modify(|state| state.ending = None);
    }

    /// Closes the page without its `agent-browser`, which may answer nothing.
    async fn abandon(&self, open: &mut Option<Page>) {
        let Some(page) = open.as_ref() else {
            return;
        };
        let tabs = std::mem::take(&mut self.record().tabs);
        end_session(&page.session).await;

        if let Some(port) = page.endpoint.chrome_port() {
            match devtools::close(port, &tabs).await {
                Ok(Some(address)) => self.record().address = Some(address),
                Ok(None) => {}
                Err(error) => {
                    log::warn!("a browser stopped responding, so it is ended: {error}");
                    self.chrome.end(port.to_owned()).await;
                }
            }
        }

        self.gone(open).await;
    }

    async fn close(&self, open: &mut Option<Page>) {
        let Some(page) = open.as_ref() else {
            return;
        };
        // Taken first, as closing one makes the one before it show.
        let tabs = std::mem::take(&mut self.record().tabs);

        for tab in tabs.iter().rev() {
            if let Err(error) = self.tell(page, &json!(["tab", "close", tab])).await {
                log::debug!("closing a browser's tab: {error}");
            }
        }

        let _ = self.tell(page, &json!(["close"])).await;
        self.gone(open).await;
    }

    /// Chrome opened `tab` from the page of `opener`; true when that is one of these.
    fn tab_opened(&self, tab: &str, opener: &str) -> bool {
        let tabs = &mut self.record().tabs;
        let ours = tabs.iter().any(|tab| tab == opener);

        if ours {
            tabs.push(tab.to_owned());
        }

        ours
    }

    /// Chrome closed `tab`; true when it was one of these.
    fn tab_closed(&self, tab: &str) -> bool {
        let tabs = &mut self.record().tabs;
        let before = tabs.len();
        tabs.retain(|open| open != tab);
        tabs.len() < before
    }

    /// Whether `tab` is the one that shows.
    fn shows(&self, tab: &str) -> bool {
        self.record().tabs.last().is_some_and(|last| last == tab)
    }

    /// Shows the last of its tabs, once the command that runs is done.
    async fn show_last_tab(self: &Arc<Self>) {
        self.with_page(|this, open| async move { this.show_last_tab_in(open).await }.boxed())
            .await
    }

    async fn show_last_tab_in(&self, open: &mut Option<Page>) {
        let last = self.record().tabs.last().cloned();
        let Some(tab) = last else {
            self.close(open).await;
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

            if port.is_some() {
                state.stuck = false;
            }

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

    /// Runs one command on `page` until it is done or the page ends.
    async fn send(&self, page: &Page, command: &Value) -> Result<Value, String> {
        let mut state = self.state.subscribe();
        let ending = async {
            let state = state.wait_for(|state| state.ending.is_some()).await;
            state.ok().and_then(|state| state.ending)
        };

        tokio::select! {
            biased;
            Some(ending) = ending => Err(ending.why().to_owned()),
            said = self.tell(page, command) => said,
        }
    }

    /// Runs one command on `page`, and on no other chat's.
    async fn tell(&self, page: &Page, command: &Value) -> Result<Value, String> {
        let settings = [
            ("AGENT_BROWSER_CDP", OsStr::new(page.endpoint.cdp())),
            ("AGENT_BROWSER_PIN_TAB", OsStr::new("1")),
            (STEALTH, OsStr::new("1")),
            ("AGENT_BROWSER_STREAM_MAX_WIDTH", OsStr::new(PICTURE_SIDE)),
            ("AGENT_BROWSER_STREAM_MAX_HEIGHT", OsStr::new(PICTURE_SIDE)),
            ("AGENT_BROWSER_STREAM_QUALITY", OsStr::new(PICTURE_QUALITY)),
        ];
        agent_browser(&self.chrome.program, &page.session, &settings, command).await
    }
}

/// Ends the `agent-browser` of `session`, which may be stuck.
async fn end_session(session: &str) {
    let file = server_shell::browser_state().join(format!("{session}.pid"));

    match tokio::fs::read_to_string(file).await {
        Ok(process) => kill(process.trim()).await,
        Err(error) => log::debug!("a browser's session has no process: {error}"),
    }
}

async fn kill(process: &str) {
    let Ok(process) = process.parse::<u32>() else {
        log::warn!("a browser's process has no number");
        return;
    };

    let killed = Command::new("kill")
        .args(["-KILL", &process.to_string()])
        .stderr(Stdio::null())
        .status()
        .await;

    if let Err(error) = killed {
        log::warn!("a browser's process did not end: {error}");
    }
}

/// Ends every process started with `argument`.
async fn end_program(argument: &str) {
    let ended = Command::new("pkill")
        .args(["-KILL", "-f", "--", argument])
        .stderr(Stdio::null())
        .status()
        .await;

    if let Err(error) = ended {
        log::warn!("a browser did not end: {error}");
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
    server_shell::prefer_oom_kill_child(&mut process, server_shell::OomScore::Tool);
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
