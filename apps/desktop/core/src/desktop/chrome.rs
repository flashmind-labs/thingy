//! The pages in the user's own Chrome, for the browser requests: tabs are
//! listed and opened through Chrome's AppleScript dictionary, and pages are
//! read and used by `page.js`, which Chrome runs in the tab through
//! `execute javascript`. That needs no extension and no restart, only
//! macOS's Automation permission for Chrome, which macOS asks for on first
//! use, and Chrome's View > Developer > Allow JavaScript from Apple Events.

use serde::Deserialize;
use std::time::Duration;
use thingy_proto::desktop::{Page, Permission, Reply, Request, Tab, TabId};

/// The JavaScript for Automation script `osascript` runs.
const RUNNER: &str = include_str!("chrome.js");
/// The function Chrome runs in a page.
const PAGE: &str = include_str!("page.js");
/// How long one script may take, under the server's wait for a reply. The
/// first one waits for the user to answer macOS's Automation prompt.
pub const SCRIPT_WAIT: Duration = Duration::from_secs(45);

/// Runs the runner script with these arguments and gives back what it printed, or why it failed.
pub type Run<'a> = &'a dyn Fn(&[String]) -> Result<String, String>;

/// Where Chrome stands for the setup sheet's Chrome step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Readiness {
    /// Thingy can read Chrome's pages.
    Ready,
    /// macOS does not let Thingy control Chrome.
    Automation,
    /// Chrome's Allow JavaScript from Apple Events is off.
    ChromeJavaScript,
    /// Chrome is not open, or has no window, so it could not be checked.
    NotRunning,
    /// Something else went wrong; Chrome may not be installed.
    Failed,
}

/// Carries out a browser request with `run`.
pub fn handle(request: Request, run: Run<'_>) -> Reply {
    match request {
        Request::BrowserTabs {} => tabs(run),
        Request::BrowserOpen { url, tab } => open(run, &url, tab),
        Request::BrowserRead { tab, max_chars } => page(
            run,
            tab,
            &serde_json::json!({ "op": "read", "max_chars": max_chars }),
        ),
        Request::BrowserFind { tab, selector, max } => page(
            run,
            tab,
            &serde_json::json!({ "op": "find", "selector": selector, "max": max }),
        ),
        Request::BrowserClick { tab, element } => act(
            run,
            tab,
            &serde_json::json!({ "op": "click", "element": element }),
        ),
        Request::BrowserType {
            tab,
            element,
            text,
            submit,
        } => act(
            run,
            tab,
            &serde_json::json!({ "op": "type", "element": element, "text": text, "submit": submit }),
        ),
        other => failed(format!("{other:?} is not a request for Chrome.")),
    }
}

/// Whether Thingy can read pages in the front window's tab now.
pub fn readiness(run: Run<'_>) -> Readiness {
    match script(
        run,
        "js",
        Some(Probe::AnyWebsite),
        &serde_json::json!({ "op": "probe" }),
    ) {
        Ok(_) => Readiness::Ready,
        Err(Failure::Missing(Permission::Automation)) => Readiness::Automation,
        Err(Failure::Missing(_)) => Readiness::ChromeJavaScript,
        Err(Failure::NotRunning | Failure::NoWindow | Failure::NoWebPage) => Readiness::NotRunning,
        Err(Failure::NoTab | Failure::Other(_)) => Readiness::Failed,
    }
}

/// Turns on Chrome's Allow JavaScript from Apple Events through its menu.
pub fn allow_javascript(run: Run<'_>) -> Result<(), String> {
    let printed = run(&["allow_javascript".to_owned()])?;

    match serde_json::from_str::<Answer>(&printed) {
        Ok(Answer { ok: true, .. }) => Ok(()),
        Ok(answer) => Err(answer.error),
        Err(e) => Err(format!("unexpected answer: {e}")),
    }
}

/// Brings the Chrome tab that already shows `url` to the front, when one
/// does, since opening the address again makes another tab or window. The
/// tab, or `None` when Chrome is not running, shows no such page or cannot
/// be asked.
pub fn focus_open(run: Run<'_>, url: &str) -> Option<TabId> {
    let answer = listed(run)?;
    // The front window's active tab first, then by window.
    let tab = answer
        .tabs
        .iter()
        .filter(|tab| shows(&tab.url, url))
        .min_by_key(|tab| (!tab.active, tab.window))?;
    let printed = run(&["focus".to_owned(), tab.id.to_string()]).ok()?;
    let focused: Answer = serde_json::from_str(&printed).ok()?;

    focused.ok.then_some(TabId(tab.id))
}

/// Opens `url` in the front window's active tab when that tab is blank,
/// such as a new tab, rather than in another one. The tab, or `None` when
/// no blank tab is in front.
pub fn open_in_blank(run: Run<'_>, url: &str) -> Option<TabId> {
    let answer = listed(run)?;
    let tab = answer
        .tabs
        .iter()
        .find(|tab| tab.active && tab.window == 1 && blank(&tab.url))?;
    let printed = run(&["open".to_owned(), url.to_owned(), tab.id.to_string()]).ok()?;
    let opened: Answer = serde_json::from_str(&printed).ok()?;

    if !opened.ok {
        return None;
    }

    // Chrome comes to the front with it.
    let _ = run(&["focus".to_owned(), tab.id.to_string()]);
    Some(TabId(tab.id))
}

/// Clicks what is at `across`, `down` (fractions of the page's view, from
/// its top left) in the active tab of the Chrome window titled `window`,
/// with the page's own script: Chrome may stay behind, and the pointer
/// stays where it is. What it clicked, or why not.
pub fn click_at(run: Run<'_>, window: &str, across: f64, down: f64) -> Result<String, String> {
    if !(0.0..=1.0).contains(&across) || !(0.0..=1.0).contains(&down) {
        return Err("the spot is outside the page".to_owned());
    }

    let answer = listed(run).ok_or("Chrome's tabs could not be listed")?;
    let tabs: Vec<Tab> = answer.tabs.into_iter().map(Tab::from).collect();
    let tab = tab_for_window(&tabs, window).ok_or("no tab of Chrome's shows that window")?;
    let request = serde_json::json!({ "op": "click_at", "across": across, "down": down });

    match script(run, "js", Some(Probe::Tab(tab)), &request) {
        Ok((_, page)) => Ok(page.detail),
        Err(failure) => Err(match reply_for(failure) {
            Reply::Failed { reason, .. } => reason,
            other => format!("{other:?}"),
        }),
    }
}

/// The tab a Chrome window titled `window` shows: the active tab whose
/// title the window's starts with, as Chrome titles a window after its
/// tab, or the only active tab when just one window is open.
pub fn tab_for_window(tabs: &[Tab], window: &str) -> Option<TabId> {
    let active: Vec<&Tab> = tabs.iter().filter(|tab| tab.active).collect();
    let titled = active
        .iter()
        .filter(|tab| !tab.title.is_empty() && window.starts_with(&tab.title))
        .max_by_key(|tab| tab.title.len());

    match (titled, active.as_slice()) {
        (Some(tab), _) => Some(tab.id),
        (None, [only]) => Some(only.id),
        (None, _) => None,
    }
}

/// Closes Chrome's tabs on `url`'s site, such as every YouTube tab for
/// "close YouTube". Gives the addresses closed.
pub fn close_site(run: Run<'_>, url: &str) -> Vec<String> {
    let Some(answer) = listed(run) else {
        return Vec::new();
    };
    let mut closed = Vec::new();

    for tab in answer.tabs.iter().filter(|tab| same_site(&tab.url, url)) {
        let done = run(&["close".to_owned(), tab.id.to_string()])
            .ok()
            .and_then(|printed| serde_json::from_str::<Answer>(&printed).ok())
            .is_some_and(|answer| answer.ok);

        if done {
            closed.push(tab.url.clone());
        }
    }

    closed
}

/// Closes the first Chrome tab that shows `url`, newest window last, as
/// undoing an open does. Whether one closed.
pub fn close_page(run: Run<'_>, url: &str) -> bool {
    let Some(answer) = listed(run) else {
        return false;
    };
    let Some(tab) = answer
        .tabs
        .iter()
        .rev()
        .find(|tab| same_page(&tab.url, url))
    else {
        return false;
    };

    run(&["close".to_owned(), tab.id.to_string()])
        .ok()
        .and_then(|printed| serde_json::from_str::<Answer>(&printed).ok())
        .is_some_and(|answer| answer.ok)
}

fn listed(run: Run<'_>) -> Option<Answer> {
    let printed = run(&["tabs".to_owned()]).ok()?;
    serde_json::from_str(&printed).ok()
}

/// Whether a tab on `tab` already shows `target`: the same page, or for a
/// site's front page, such as "open YouTube", any page of that site, which
/// stays where it is.
pub fn shows(tab: &str, target: &str) -> bool {
    let root = url::Url::parse(target.trim())
        .is_ok_and(|url| url.path().trim_end_matches('/').is_empty() && url.query().is_none());

    match root {
        true => same_site(tab, target),
        false => same_page(tab, target),
    }
}

/// Whether two web addresses are on the same site: their hosts, without a
/// leading `www.` or `m.`, match.
pub fn same_site(a: &str, b: &str) -> bool {
    match (site_key(a), site_key(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn site_key(address: &str) -> Option<String> {
    let url = url::Url::parse(address.trim()).ok()?;

    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }

    let host = url.host_str()?;
    let host = host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("m."))
        .unwrap_or(host);
    // A host with no dot left names no site.
    host.contains('.').then(|| host.to_owned())
}

/// Whether a tab on `address` shows nothing yet, as a new tab does.
fn blank(address: &str) -> bool {
    let address = address.trim();
    address.is_empty()
        || address == "about:blank"
        || address.starts_with("chrome://newtab")
        || address.starts_with("chrome-search://local-ntp")
}

/// Whether two web addresses show the same page: `http` or `https`, a
/// leading `www.`, a trailing slash and a fragment aside.
pub fn same_page(a: &str, b: &str) -> bool {
    match (page_key(a), page_key(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn page_key(address: &str) -> Option<(String, String, Option<String>)> {
    let url = url::Url::parse(address.trim()).ok()?;

    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }

    let host = url.host_str()?;
    let host = host.strip_prefix("www.").unwrap_or(host).to_owned();
    let path = url.path().trim_end_matches('/').to_owned();
    Some((host, path, url.query().map(str::to_owned)))
}

/// The runner's arguments: the script itself, then what it does.
pub fn osascript_args(args: &[String]) -> Vec<String> {
    let mut all = vec![
        "-l".to_owned(),
        "JavaScript".to_owned(),
        "-e".to_owned(),
        RUNNER.to_owned(),
    ];
    all.extend(args.iter().cloned());
    all
}

fn tabs(run: Run<'_>) -> Reply {
    let printed = match run(&["tabs".to_owned()]) {
        Ok(printed) => printed,
        Err(e) => return reply_for(classify(&e, 0)),
    };

    match serde_json::from_str::<Answer>(&printed) {
        Ok(Answer { ok: true, tabs, .. }) => Reply::Tabs {
            tabs: tabs.into_iter().map(Into::into).collect(),
        },
        Ok(answer) => reply_for(classify(&answer.error, answer.number)),
        Err(e) => failed(format!("Chrome answered something unexpected: {e}")),
    }
}

fn open(run: Run<'_>, url: &str, tab: Option<TabId>) -> Reply {
    let args = vec![
        "open".to_owned(),
        url.to_owned(),
        tab.map(|tab| tab.to_string()).unwrap_or_default(),
    ];
    let printed = match run(&args) {
        Ok(printed) => printed,
        Err(e) => return reply_for(classify(&e, 0)),
    };

    match serde_json::from_str::<Answer>(&printed) {
        Ok(Answer { ok: true, tab, .. }) => Reply::Done {
            detail: format!("Opened {url} in Chrome's tab {tab}."),
        },
        Ok(answer) => reply_for(classify(&answer.error, answer.number)),
        Err(e) => failed(format!("Chrome answered something unexpected: {e}")),
    }
}

/// A read or a find: the page with its numbered elements, secrets blanked
/// by the privacy shield.
fn page(run: Run<'_>, tab: Option<TabId>, request: &serde_json::Value) -> Reply {
    let shown = |text: String| super::privacy::shown(&text).into_owned();

    match script(run, "js", tab.map(Probe::Tab), request) {
        Ok((tab, page)) => Reply::Page(Page {
            tab,
            title: shown(page.title),
            url: shown(page.url),
            text: shown(page.text),
            truncated: page.truncated,
        }),
        Err(failure) => reply_for(failure),
    }
}

/// A click or typing: what it did.
fn act(run: Run<'_>, tab: Option<TabId>, request: &serde_json::Value) -> Reply {
    match script(run, "js", tab.map(Probe::Tab), request) {
        Ok((_, page)) => Reply::Done {
            detail: page.detail,
        },
        Err(failure) => reply_for(failure),
    }
}

/// Runs `page.js` with `request` in `tab`, and reads its answer.
fn script(
    run: Run<'_>,
    op: &str,
    tab: Option<Probe>,
    request: &serde_json::Value,
) -> Result<(TabId, PageAnswer), Failure> {
    let code = format!("{PAGE}({request})");
    let tab = match tab {
        Some(Probe::Tab(tab)) => tab.to_string(),
        Some(Probe::AnyWebsite) => "web".to_owned(),
        None => String::new(),
    };
    let args = vec![op.to_owned(), tab, code];
    let printed = run(&args).map_err(|e| classify(&e, 0))?;
    let answer: Answer = serde_json::from_str(&printed)
        .map_err(|e| Failure::Other(format!("Chrome answered something unexpected: {e}")))?;

    if !answer.ok {
        return Err(classify(&answer.error, answer.number));
    }

    // Chrome gives nothing back when its JavaScript setting is off on some
    // versions, rather than an error.
    let Some(result) = answer.result else {
        return Err(Failure::Missing(Permission::ChromeJavaScript));
    };
    let page: PageAnswer = serde_json::from_str(&result)
        .map_err(|e| Failure::Other(format!("The page answered something unexpected: {e}")))?;

    match page.error {
        Some(error) => Err(Failure::Other(error)),
        None => Ok((TabId(answer.tab), page)),
    }
}

/// Which tab a script runs in, when not the front window's active tab.
enum Probe {
    Tab(TabId),
    /// Any tab showing a website, for checking that pages can be read.
    AnyWebsite,
}

/// Why a browser request failed.
#[derive(Debug, PartialEq, Eq)]
enum Failure {
    Missing(Permission),
    NotRunning,
    NoWindow,
    NoTab,
    /// The tab shows one of Chrome's own pages, such as a new tab.
    NoWebPage,
    Other(String),
}

/// The failure an error from the runner or from Chrome means.
fn classify(error: &str, number: i64) -> Failure {
    let lower = error.to_lowercase();

    if number == -1743
        || lower.contains("-1743")
        || lower.contains("not authorized to send apple events")
    {
        return Failure::Missing(Permission::Automation);
    }

    if lower.contains("javascript through applescript")
        || lower.contains("javascript from apple events")
    {
        return Failure::Missing(Permission::ChromeJavaScript);
    }

    match error {
        "not_running" => Failure::NotRunning,
        "no_window" => Failure::NoWindow,
        "no_tab" => Failure::NoTab,
        "no_web_page" => Failure::NoWebPage,
        _ => Failure::Other(error.trim().to_owned()),
    }
}

fn reply_for(failure: Failure) -> Reply {
    match failure {
        Failure::Missing(permission) => Reply::Failed {
            reason: match permission {
                Permission::Automation => "macOS does not let Thingy control Google Chrome.",
                _ => "Chrome's Allow JavaScript from Apple Events is off, so Thingy cannot read its pages.",
            }
            .to_owned(),
            missing: Some(permission),
        },
        Failure::NotRunning => {
            failed("Chrome is not open. chrome_open opens a page, and Chrome with it.")
        }
        Failure::NoWindow => failed("Chrome has no window open. chrome_open opens one."),
        Failure::NoTab => failed("Chrome has no such tab. List them with chrome_tabs."),
        Failure::NoWebPage => failed(
            "That tab shows one of Chrome's own pages, not a website. Open an address with \
             chrome_open, or name a tab from chrome_tabs.",
        ),
        Failure::Other(reason) => failed(reason),
    }
}

fn failed(reason: impl Into<String>) -> Reply {
    Reply::Failed {
        reason: reason.into(),
        missing: None,
    }
}

/// The runner's answer.
#[derive(Debug, Deserialize)]
struct Answer {
    ok: bool,
    #[serde(default)]
    error: String,
    #[serde(default)]
    number: i64,
    #[serde(default, deserialize_with = "tab_id")]
    tab: i64,
    #[serde(default)]
    tabs: Vec<TabAnswer>,
    /// What `page.js` gave back, itself JSON.
    #[serde(default)]
    result: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TabAnswer {
    #[serde(deserialize_with = "tab_id")]
    id: i64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    window: u32,
    #[serde(default)]
    active: bool,
}

/// A tab's id, which Chrome gives as a number or, in newer versions, as a
/// string of digits.
fn tab_id<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Id {
        Number(i64),
        Text(String),
    }

    match Id::deserialize(deserializer)? {
        Id::Number(id) => Ok(id),
        Id::Text(text) => text
            .trim()
            .parse()
            .map_err(|_| serde::de::Error::custom(format!("Chrome gave the tab id {text:?}"))),
    }
}

impl From<TabAnswer> for Tab {
    fn from(tab: TabAnswer) -> Self {
        Self {
            id: TabId(tab.id),
            title: tab.title,
            url: tab.url,
            window: tab.window,
            active: tab.active,
        }
    }
}

/// What `page.js` answers.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct PageAnswer {
    title: String,
    url: String,
    text: String,
    truncated: bool,
    detail: String,
    error: Option<String>,
}

/// Runs the runner with `osascript`, giving up after `SCRIPT_WAIT`.
#[cfg(target_os = "macos")]
pub fn osascript(args: &[String]) -> Result<String, String> {
    use std::{
        io::Read,
        process::{Command, Stdio},
        time::Instant,
    };

    let mut child = Command::new("/usr/bin/osascript")
        .args(osascript_args(args))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not run osascript: {e}"))?;
    // Read while it runs, so a long list of tabs never fills a pipe.
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();

            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_string(&mut text);
            }

            text
        })
    };
    let out = reader(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = reader(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + SCRIPT_WAIT;

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(30)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Chrome did not answer in time.".to_owned());
            }
            Err(e) => return Err(format!("osascript failed: {e}")),
        }
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();

    match status.success() {
        true => Ok(out.trim().to_owned()),
        false => Err(err.trim().to_owned()),
    }
}

#[cfg(test)]
#[path = "../tests/desktop_chrome.rs"]
mod tests;
