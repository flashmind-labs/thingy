//! `thingy-desktop/1`: the screen, keyboard and mouse of the Mac an app runs
//! on, for the assistant on its server. The app dials its server with
//! `DESKTOP_ALPN` and keeps the connection open; the server opens a stream on
//! it per task. Each stream is one session: requests and replies go in turn,
//! each a frame (`write_frame`, `read_frame`). The session remembers its last
//! screenshot, so a point is in that screenshot's pixels (screen points
//! before the first one), and its last tree, so a click can name an element
//! by its index. An app that keeps its trees as tables says so with
//! `Tree::table`: then a click may name an element of any recent table with
//! `Target::Ref`, and `Act` runs an action and waits for the screen to change.
//! An action waits while the user has taken over the mouse or keyboard; a
//! server that says `Begin::holds` gets `Reply::Holding` frames meanwhile.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{fmt, io, path::PathBuf, str::FromStr, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The ALPN of the desktop link, which the app dials and the server serves.
pub const DESKTOP_ALPN: &[u8] = b"thingy-desktop/1";

/// The largest frame either side takes: a screenshot fits with room to spare.
pub const MAX_FRAME: usize = 16 * 1024 * 1024;

/// Sites said by name, and their addresses: "open twitter" opens a page,
/// never an app.
pub const SITES: &[(&str, &str)] = &[
    ("youtube", "https://www.youtube.com"),
    ("github", "https://github.com"),
    ("gmail", "https://mail.google.com"),
    ("google", "https://www.google.com"),
    ("twitter", "https://x.com"),
    ("x", "https://x.com"),
    ("reddit", "https://www.reddit.com"),
    ("wikipedia", "https://en.wikipedia.org"),
    ("amazon", "https://www.amazon.com"),
    ("linkedin", "https://www.linkedin.com"),
    ("netflix", "https://www.netflix.com"),
    ("hacker news", "https://news.ycombinator.com"),
    ("google maps", "https://www.google.com/maps"),
    ("google calendar", "https://calendar.google.com"),
    ("google drive", "https://drive.google.com"),
];

/// Writes `value` as one frame: its length as 4 bytes big-endian, then named msgpack.
pub async fn write_frame<T: Serialize>(
    out: &mut (impl AsyncWrite + Unpin),
    value: &T,
) -> io::Result<()> {
    let bytes = rmp_serde::to_vec_named(value).map_err(io::Error::other)?;
    let len = u32::try_from(bytes.len())
        .ok()
        .filter(|len| *len as usize <= MAX_FRAME)
        .ok_or_else(|| io::Error::other("frame too large"))?;
    out.write_all(&len.to_be_bytes()).await?;
    out.write_all(&bytes).await?;
    out.flush().await
}

/// Reads one frame, or `None` when the other side finished the stream.
pub async fn read_frame<T: DeserializeOwned>(
    input: &mut (impl AsyncRead + Unpin),
) -> io::Result<Option<T>> {
    let mut len = [0; 4];

    match input.read_exact(&mut len).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }

    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::other("frame too large"));
    }

    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes).await?;
    rmp_serde::from_slice(&bytes)
        .map(Some)
        .map_err(io::Error::other)
}

/// What the caller sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Request {
    /// The main display as a JPEG, scaled so its longer side is at most
    /// `max_side` pixels.
    Screenshot {
        max_side: u32,
    },
    /// The frontmost app's accessibility tree, at most `max_elements`
    /// elements, each numbered for `Target::Element`.
    Tree {
        max_elements: u32,
    },
    Click {
        target: Target,
        button: MouseButton,
        /// 2 for a double click.
        count: u8,
    },
    /// Types `text` into whatever has focus.
    Type {
        text: String,
    },
    Key {
        press: KeyPress,
    },
    /// Scrolls by lines: positive `dy` is down, positive `dx` is right.
    /// At `at` when given, else where the pointer is.
    Scroll {
        at: Option<Target>,
        dx: i32,
        dy: i32,
    },
    /// Opens an app by name or bundle id, or a URL in its app.
    Open {
        target: String,
    },
    /// The windows on screen, frontmost first.
    Windows {},
    /// Which of the permissions desktop control needs are granted.
    Permissions {},
    /// The assistant starts on `goal`: the app shows that it is working and
    /// offers Stop until `End`.
    Begin {
        goal: String,
        /// The server reads `Reply::Holding` before a reply, so the app may
        /// send it while an action waits for the user. False from servers
        /// released before it, which get no such frame.
        #[serde(default)]
        holds: bool,
        /// How the planner wants this task done on the Mac: `None` leaves it
        /// to the user's setting there. Sent again mid-task when the planner
        /// changes its mind; apps released before it ignore it and work in
        /// the foreground.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        work: Option<Work>,
    },
    /// The assistant is done with the Mac for now.
    End {},
    /// Chrome's open tabs, answered with `Reply::Tabs`.
    BrowserTabs {},
    /// Opens `url` in Chrome: in `tab` when given, else in a new tab of the
    /// front window. Answered with `Reply::Done` naming the tab.
    BrowserOpen {
        url: String,
        #[serde(default)]
        tab: Option<TabId>,
    },
    /// A tab's text and the elements on it that can be used, each numbered
    /// for `ElementRef`; the front window's active tab when `tab` is not
    /// given. Answered with `Reply::Page`.
    BrowserRead {
        #[serde(default)]
        tab: Option<TabId>,
        /// The longest text the reply carries.
        max_chars: u32,
    },
    /// The elements matching the CSS `selector`, at most `max`, numbered
    /// like `BrowserRead`'s. Answered with `Reply::Page`.
    BrowserFind {
        #[serde(default)]
        tab: Option<TabId>,
        selector: String,
        max: u32,
    },
    /// Clicks an element a read or find numbered.
    BrowserClick {
        #[serde(default)]
        tab: Option<TabId>,
        element: ElementRef,
    },
    /// Puts `text` in a field a read or find numbered, replacing what it
    /// held, and presses Return after it when `submit`.
    BrowserType {
        #[serde(default)]
        tab: Option<TabId>,
        element: ElementRef,
        text: String,
        #[serde(default)]
        submit: bool,
    },
    /// Signs in to `slug`, an app that redirects to this computer such as
    /// Fastmail, the way the Apps page does: the app opens the sign-in in
    /// the browser, catches the redirect and finishes with the server. `add`
    /// signs in another account of an app that holds several. It needs no
    /// `Begin`, and is answered `Done` once connected, else `Failed`. Apps
    /// released before it cannot read it and drop the stream.
    ConnectApp {
        slug: String,
        #[serde(default)]
        add: bool,
    },
    /// Searches Homebrew for formulae and casks matching `query`. Like
    /// `ConnectApp` it needs no `Begin`; answered `Done` with brew's output,
    /// else `Failed`. Apps released before it drop the stream.
    BrewSearch {
        query: BrewName,
    },
    /// Installs the formula `name`, or the cask when `cask`, with Homebrew.
    /// The server sends it only after the user allowed that one install.
    /// Answered `Done` with the end of brew's output, else `Failed`.
    BrewInstall {
        name: BrewName,
        #[serde(default)]
        cask: bool,
    },
    /// Runs `command` with the user's login shell, in `cwd` or else their
    /// home folder, with no input, for at most `timeout_secs` (capped at
    /// `COMMAND_TIMEOUT_MAX_SECS`). Like `BrewSearch` it needs no `Begin`;
    /// answered `Ran`, else `Failed` when it could not start. Apps released
    /// before it drop the stream.
    RunCommand {
        command: String,
        #[serde(default)]
        cwd: Option<PathBuf>,
        timeout_secs: u64,
    },
    /// Starts `command` like `RunCommand`, but in a terminal of its own with
    /// its input open, so it can ask for things. Like `RunCommand` it needs
    /// no `Begin`; answered `Session` with what it printed in its first
    /// moments, else `Failed`. The session stays until `StopSession`, until
    /// it has been left alone for a while, or until the link ends. Apps
    /// released before it drop the stream.
    StartSession {
        command: String,
        #[serde(default)]
        cwd: Option<PathBuf>,
    },
    /// What session `session` printed since the last read, waiting up to
    /// `wait_ms` for something new. Answered `Session`, else `Failed`.
    ReadSession {
        session: u32,
        wait_ms: u32,
    },
    /// Types `text` and Enter into session `session`, then answers `Session`
    /// with what followed, else `Failed`.
    WriteSession {
        session: u32,
        text: String,
    },
    /// Waits until everything the command behind `watch` started has ended,
    /// then answers `Done`. Sent only for a `watch` the app gave.
    AwaitCommand {
        watch: u32,
    },
    /// Stops session `session` and everything it started. Answered `Done`.
    StopSession {
        session: u32,
    },
    /// Reads the file at `path` (a leading `~` is the user's home folder) to
    /// send it to the user in the chat. Like `BrewSearch` it needs no
    /// `Begin`; answered `File`, else `Failed` when it is missing, not a file
    /// or larger than `MAX_READ_FILE`. Apps released before it drop the stream.
    ReadFile {
        path: PathBuf,
    },
    /// Saves `data` as the file at `path` (a leading `~` is the user's home
    /// folder), creating missing folders. An existing file is replaced only
    /// when `overwrite`. The server sends it only after the user allowed that
    /// one save, and never more than `MAX_SAVE_FILE` bytes. Like `ReadFile`
    /// it needs no `Begin`; answered `Saved`, else `Failed`. Apps released
    /// before it drop the stream.
    SaveFile {
        path: PathBuf,
        data: FileBytes,
        #[serde(default)]
        overwrite: bool,
    },
    /// Runs `action` (a click, typing, a key, a scroll or an open), then
    /// waits up to `settle_ms` for the screen to change and reads it again,
    /// with at most `max_elements` elements. Answered with `Reply::Acted`, or
    /// `Failed` when the action failed. Only sent to an app whose trees carry
    /// a `table`; older apps cannot read it.
    Act {
        action: Box<Request>,
        settle_ms: u32,
        max_elements: u32,
    },
    /// Starts the stdio MCP server `command` with `args` and `env` on the
    /// Mac, with the `PATH` of the user's login shell, and stops it when the
    /// stream ends. It must be the stream's first frame and needs no
    /// `Begin`. Answered `Done` once the process runs, else `Failed`; after
    /// `Done` the stream carries the server's newline-delimited JSON-RPC
    /// both ways, unframed, until either side ends it. Apps released before
    /// it drop the stream.
    McpStdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: StdioEnv,
    },
    /// Runs `command` like `RunCommand`, with the user's secrets through
    /// Thingy's proxy on the server. The app listens on its loopback for the
    /// command's proxy traffic and carries each connection to the server on
    /// a stream it opens on the link, starting with `MacStream::Tunnel`
    /// naming `secrets.tunnel`. The command gets each placeholder by name,
    /// the proxy variables in `PROXY_VARS` pointing at that listener, and the
    /// proxy's CA in the files `CA_BUNDLE_VARS` and `NODE_CA_VAR` name. Real
    /// values stay on the server. Answered `Ran`, else `Failed`. Apps
    /// released before it drop the stream.
    RunWithSecrets {
        command: String,
        #[serde(default)]
        cwd: Option<PathBuf>,
        timeout_secs: u64,
        secrets: SecretsProxy,
    },
    /// Calls `tool` on the local desktop MCP server `server` with
    /// `arguments_json` (a JSON object encoded as text). Needs no `Begin`;
    /// answered `McpResult`, else `Failed`.
    McpCall {
        server: String,
        tool: String,
        arguments_json: String,
    },
    /// Records "Always allow" for `tool` (uppercase agent tool name) on the
    /// local desktop MCP server `server`. Needs no `Begin`; answered `Done`,
    /// else `Failed`.
    AllowLocalMcpTool {
        server: String,
        tool: String,
    },
}

/// The variables that send a command's web traffic to the secrets proxy.
pub const PROXY_VARS: [&str; 4] = ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"];
/// The variables that name the bundle of CAs, the proxy's included, a
/// command trusts.
pub const CA_BUNDLE_VARS: [&str; 4] = [
    "SSL_CERT_FILE",
    "REQUESTS_CA_BUNDLE",
    "CURL_CA_BUNDLE",
    "GIT_SSL_CAINFO",
];
/// The variable that names the proxy's CA alone, for Node.
pub const NODE_CA_VAR: &str = "NODE_EXTRA_CA_CERTS";

/// What a command on the Mac needs to use secrets through the server's
/// proxy, for `Request::RunWithSecrets`. It carries no secret's value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretsProxy {
    /// Names the command's tunnel to the server, for as long as it runs.
    pub tunnel: TunnelKey,
    /// Each secret's name and the placeholder the command gets for it.
    pub placeholders: std::collections::BTreeMap<String, String>,
    /// The proxy's CA, PEM encoded: made anew each time the server starts.
    pub ca_pem: String,
}

/// A random key that lets the Mac open tunnels to the server's proxy while
/// one command runs. `Debug` hides it.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TunnelKey(String);

impl TunnelKey {
    /// A new random key.
    pub fn generate() -> Self {
        Self(uuid::Uuid::new_v4().simple().to_string())
    }
}

impl fmt::Debug for TunnelKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TunnelKey(..)")
    }
}

/// The first frame of a bidirectional stream the app opens on the desktop
/// link. A server released before it never accepts the stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MacStream {
    /// The rest of the stream is one connection of a command's to the
    /// secrets proxy, unframed, for the command `key` was given to. The
    /// server ends the stream when `key` is not live.
    Tunnel { key: TunnelKey },
}

/// The environment a stdio MCP server gets. Its values may be secrets, so
/// `Debug` shows only the names.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StdioEnv(pub std::collections::BTreeMap<String, String>);

impl fmt::Debug for StdioEnv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
}

/// Where the assistant works on the Mac.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Default,
    Serialize,
    Deserialize,
    strum::Display,
    strum::EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Work {
    /// The target app comes to the front, and real clicks and keys may
    /// move the pointer for a moment.
    #[default]
    Foreground,
    /// The user keeps their pointer, keyboard and front window: actions go
    /// to the target app through accessibility and events posted to it.
    Background,
}

/// A table of elements on the Mac: each tree an app reads, numbered from its
/// start. The app keeps its last few tables, so an element of one stays
/// usable after a newer one was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TableId(pub u64);

impl fmt::Display for TableId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A Homebrew formula or cask name, or a word to search for: lowercase
/// letters, digits and `@._+-`, starting with a letter or digit, so it can
/// never be read as one of brew's options.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct BrewName(String);

/// The longest `BrewName`.
pub const BREW_NAME_MAX: usize = 100;

impl TryFrom<String> for BrewName {
    type Error = String;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        let starts_well = name
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit());
        let allowed = name.chars().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '@' | '.' | '_' | '+' | '-')
        });

        if !starts_well || !allowed || name.len() > BREW_NAME_MAX {
            return Err(format!(
                "{name:?} is not a Homebrew name: use lowercase letters, digits and @._+-, \
                 starting with a letter or digit"
            ));
        }

        Ok(Self(name))
    }
}

impl FromStr for BrewName {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::try_from(name.trim().to_owned())
    }
}

impl From<BrewName> for String {
    fn from(name: BrewName) -> Self {
        name.0
    }
}

impl AsRef<str> for BrewName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BrewName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A Chrome tab, by the id Chrome gives it for as long as Chrome runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabId(pub i64);

impl fmt::Display for TabId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// An element of a page, by the number a read gave it. It keeps that number
/// on later reads for as long as the page keeps the element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ElementRef(pub u32);

impl fmt::Display for ElementRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Where a click or scroll lands.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Target {
    /// An element from the session's last tree.
    Element { index: u32 },
    /// A point in the last screenshot's pixels.
    Point { x: f64, y: f64 },
    /// Element `index` of table `table`. The app reads the element again
    /// before acting and refuses it as stale when its role, its name or its
    /// place changed since. Only sent to an app whose trees carry a `table`.
    Ref { table: TableId, index: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MouseButton {
    #[default]
    Left,
    Right,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    strum::AsRefStr,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::Display,
)]
pub enum Modifier {
    #[strum(
        to_string = "cmd",
        serialize = "command",
        serialize = "meta",
        serialize = "super"
    )]
    Command,
    #[strum(serialize = "shift")]
    Shift,
    #[strum(to_string = "option", serialize = "opt", serialize = "alt")]
    Option,
    #[strum(to_string = "ctrl", serialize = "control")]
    Control,
    #[strum(serialize = "fn")]
    Function,
}

/// One key with the modifiers held for it, written like `cmd+shift+t`.
/// `key` is a lowercase name: a letter, digit or symbol, or one of the
/// named keys such as `return`, `tab`, `escape`, `space`, `left` or `f5`.
/// The app refuses a name it does not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyPress {
    pub key: String,
    #[serde(default)]
    pub modifiers: Vec<Modifier>,
}

impl FromStr for KeyPress {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim().to_lowercase();
        // A trailing "+" is the plus key itself, as in "cmd++".
        let (mods, key) = match text.strip_suffix("++") {
            Some(mods) => (mods, "+".to_owned()),
            None => match text.rsplit_once('+') {
                Some((mods, key)) => (mods, key.to_owned()),
                None => ("", text.clone()),
            },
        };
        let key = match key.as_str() {
            "plus" => "+".to_owned(),
            "enter" => "return".to_owned(),
            "esc" => "escape".to_owned(),
            "backspace" => "delete".to_owned(),
            _ => key,
        };

        if key.is_empty() {
            return Err(format!("{text:?} names no key"));
        }

        let mut modifiers = Vec::new();

        for word in mods.split('+').filter(|word| !word.is_empty()) {
            let modifier = word
                .parse::<Modifier>()
                .map_err(|_| format!("{word:?} is not a modifier"))?;
            if !modifiers.contains(&modifier) {
                modifiers.push(modifier);
            }
        }

        modifiers.sort();
        Ok(Self { key, modifiers })
    }
}

impl fmt::Display for KeyPress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for modifier in &self.modifiers {
            write!(f, "{}+", modifier.as_ref())?;
        }

        f.write_str(&self.key)
    }
}

impl KeyPress {
    /// What this press closes beyond the front tab: `cmd+q` quits the app,
    /// `cmd+shift+w` closes its window, `cmd+option+w` all its windows and
    /// `cmd+shift+q` logs out. `None` for every other press, `cmd+w` included.
    pub fn closes_more(&self) -> Option<Closes> {
        let mut held: Vec<Modifier> = self
            .modifiers
            .iter()
            .copied()
            .filter(|modifier| *modifier != Modifier::Function)
            .collect();
        held.sort();
        held.dedup();

        use Modifier::{Command, Option as Opt, Shift};
        Some(match (self.key.as_str(), held.as_slice()) {
            ("q", [Command] | [Command, Opt]) => Closes::App,
            ("escape", [Command, Opt]) => Closes::App,
            ("w", [Command, Shift]) => Closes::Window,
            ("w", [Command, Opt] | [Command, Shift, Opt]) => Closes::Windows,
            ("q", [Command, Shift] | [Command, Shift, Opt]) => Closes::Session,
            _ => return None,
        })
    }
}

/// More than one tab a key press closes, from `KeyPress::closes_more`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::Display)]
pub enum Closes {
    /// The front window and every tab in it.
    #[strum(to_string = "closes the whole window")]
    Window,
    /// Every window of the front app.
    #[strum(to_string = "closes every window of the app")]
    Windows,
    /// The front app, with all its windows.
    #[strum(to_string = "quits the whole app")]
    App,
    /// The user's Mac session.
    #[strum(to_string = "logs the user out")]
    Session,
}

/// Words that ask to quit an app, in English, Spanish and Dutch. Not
/// "exit", which is as often "exit full screen".
const QUIT_WORDS: &[&str] = &["quit", "salir", "sal", "afsluiten"];
/// Words for a window.
const WINDOW_WORDS: &[&str] = &["window", "ventana", "venster"];
/// Words for every window.
const WINDOWS_WORDS: &[&str] = &["windows", "ventanas", "vensters"];
/// Words that ask for all of something.
const ALL_WORDS: &[&str] = &[
    "all",
    "every",
    "everything",
    "todas",
    "todo",
    "todos",
    "alle",
];

impl Closes {
    /// Whether `words`, what the user said, ask for this much: "quit Chrome"
    /// for the app, "close the window" for a window, "close all windows" for
    /// every window and "log out" for the session. Asking for more allows
    /// less: quitting allows closing windows.
    pub fn asked_in(self, words: &str) -> bool {
        let words = words.to_lowercase();
        let tokens: Vec<&str> = words
            .split(|c: char| !c.is_alphanumeric())
            .filter(|token| !token.is_empty())
            .collect();
        let has = |set: &[&str]| tokens.iter().any(|token| set.contains(token));
        let quit = has(QUIT_WORDS);
        let windows = has(WINDOWS_WORDS) || (has(WINDOW_WORDS) && has(ALL_WORDS));

        match self {
            Self::App => quit,
            Self::Windows => quit || windows,
            Self::Window => quit || windows || has(WINDOW_WORDS),
            Self::Session => {
                tokens.windows(2).any(|pair| {
                    matches!(
                        pair,
                        ["log" | "sign", "out"] | ["cerrar" | "cierra", "sesión" | "sesion"]
                    )
                }) || has(&["logout", "uitloggen", "afmelden"])
            }
        }
    }
}

/// The app's answer to one request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Reply {
    Screenshot(Screenshot),
    Tree(Tree),
    /// An action ran; `detail` says what it did, such as "pressed Save".
    Done {
        detail: String,
    },
    Windows {
        windows: Vec<Window>,
    },
    Permissions(Permissions),
    Failed {
        reason: String,
        /// Set when a permission the user has not granted stopped it.
        #[serde(default)]
        missing: Option<Permission>,
    },
    /// The person pressed Stop: the session is over and the app ends the stream.
    Stopped {},
    /// Chrome's tabs, for `BrowserTabs`.
    Tabs {
        tabs: Vec<Tab>,
    },
    /// A page, for `BrowserRead` and `BrowserFind`.
    Page(Page),
    /// An action ran, for `Act`.
    Acted(Acted),
    /// A command ran, for `RunCommand`.
    Ran(CommandRun),
    /// A file's bytes, for `ReadFile`.
    File(MacFile),
    /// Where a file was saved, for `SaveFile`.
    Saved(SavedFile),
    /// A command session's new output, for `StartSession`, `ReadSession`
    /// and `WriteSession`.
    Session(SessionRead),
    /// Not an answer: the request waits for the user, for `held`, and its
    /// reply follows. Sent every `HOLDING_EVERY` while it waits, and only in
    /// a session whose `Begin` set `holds`. A server that gets one waits on.
    Holding {
        held: Held,
    },
    /// A local desktop MCP tool's output, for `McpCall`.
    McpResult {
        content: Vec<LocalMcpContent>,
        #[serde(default)]
        is_error: bool,
    },
}

/// How often the app says it still holds an action for the user: well
/// within the time a server waits for a reply.
pub const HOLDING_EVERY: Duration = Duration::from_secs(15);

/// The largest file a `ReadFile` reads, so its reply fits in a frame.
pub const MAX_READ_FILE: u64 = 15 * 1024 * 1024;

/// The largest file a `SaveFile` carries, so the request fits in a frame
/// like a `ReadFile` reply.
pub const MAX_SAVE_FILE: u64 = MAX_READ_FILE;

/// A file's bytes, logged only by their count.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FileBytes(#[serde(with = "serde_bytes")] pub Vec<u8>);

impl fmt::Debug for FileBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

/// A file saved for `SaveFile`: its full path on the Mac and its size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedFile {
    pub path: PathBuf,
    pub size: u64,
}

/// A file read for `ReadFile`: its name, without the folder, and its bytes.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacFile {
    pub name: String,
    #[serde(with = "serde_bytes")]
    pub data: Vec<u8>,
}

impl fmt::Debug for MacFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MacFile")
            .field("name", &self.name)
            .field("data", &format_args!("{} bytes", self.data.len()))
            .finish()
    }
}

/// The longest a `RunCommand` may run.
pub const COMMAND_TIMEOUT_MAX_SECS: u64 = 15 * 60;

/// How a `RunCommand` ended: its exit code, `None` when a signal ended it,
/// and the end of what it wrote to each stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandRun {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// It ran out of time and was killed, with everything it started.
    pub timed_out: bool,
    /// For `AwaitCommand`, when something the command started still runs.
    #[serde(default)]
    pub watch: Option<u32>,
}

/// What a command session printed since it was last read, with any secret
/// typed into it hidden, and whether it still runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRead {
    pub session: u32,
    pub output: String,
    pub running: bool,
    /// Its exit code once it ended, `None` while it runs or when a signal
    /// ended it.
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// For `AwaitCommand`, on the answer to `StartSession` while it runs.
    #[serde(default)]
    pub watch: Option<u32>,
}

/// What `Act` did: the action's detail, the screen after it and how long
/// each part took.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Acted {
    /// What the action did, such as "pressed Save".
    pub detail: String,
    /// The screen once it changed, or when the wait ran out; `None` when it
    /// could not be read.
    #[serde(default)]
    pub screen: Option<Tree>,
    /// Whether the screen changed within the wait.
    #[serde(default)]
    pub changed: bool,
    #[serde(default)]
    pub timing: ActTiming,
}

/// Milliseconds spent on each part of an `Act`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ActTiming {
    /// Running the action.
    pub act_ms: u32,
    /// Waiting for the screen to change.
    pub settle_ms: u32,
    /// Reading the screen after.
    pub read_ms: u32,
}

/// What the app pushes to its server unasked, each a frame on a
/// unidirectional stream it opens on the desktop link. While live mode is on
/// and the assistant may use the Mac, the app opens one stream and pushes
/// the screen each time it changes, at most a few times a second; it
/// finishes the stream when live mode ends. A server released before it
/// never accepts the stream. `Access` goes out alone on a stream of its own,
/// once the link is up and again each time the user changes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
#[expect(
    clippy::large_enum_variant,
    reason = "a push is read and handled one frame at a time"
)]
pub enum Push {
    Screen(ScreenUpdate),
    /// What the user lets the assistant do on this Mac. An app released
    /// before it never sends it, and its server allows everything; a server
    /// released before it drops the stream.
    Access(Access),
    /// Local MCP servers saved on this computer and ready to use, pushed on
    /// connect and whenever they or their permissions change.
    LocalMcp(Vec<LocalMcpServer>),
}

/// Prefix of every local desktop MCP server id (`mcp_local--`), distinct from
/// server-stored custom MCP ids (`mcp_` with single hyphens).
pub const LOCAL_MCP_PREFIX: &str = "mcp_local--";

/// Whether `id` names a local desktop MCP server.
pub fn is_local_mcp(id: &str) -> bool {
    id.starts_with(LOCAL_MCP_PREFIX)
}

/// One local MCP server saved on the user's computer, advertised on the
/// desktop link while that computer is connected. Never carries URLs,
/// commands, tokens or environment values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalMcpServer {
    /// Starts with [`LOCAL_MCP_PREFIX`].
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub instructions: Option<String>,
    #[serde(default)]
    pub tools: Vec<LocalMcpTool>,
    pub level: crate::PermissionLevel,
    /// Uppercase agent tool names allowed without asking under `Ask`.
    #[serde(default)]
    pub allowed: Vec<String>,
}

/// One enabled tool of a [`LocalMcpServer`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalMcpTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// JSON Schema object encoded as JSON text.
    pub input_schema_json: String,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub destructive: bool,
}

/// One content item returned by a local desktop MCP tool call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LocalMcpContent {
    Text(String),
    Blob {
        #[serde(default)]
        uri: Option<String>,
        #[serde(default)]
        mime_type: Option<String>,
        data: String,
    },
}

/// What the user lets the assistant do on their Mac, by group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Access {
    /// Run commands, read and save files, and use Homebrew. Needs no
    /// permission and shows nothing on screen.
    pub commands: bool,
    /// See the screen and use the mouse and keyboard, Chrome's pages
    /// included. Needs Accessibility and Screen Recording.
    pub screen: bool,
}

impl Access {
    /// Everything, as before the groups were apart.
    pub const ALL: Self = Self {
        commands: true,
        screen: true,
    };

    /// Whether the assistant may use the Mac at all.
    pub fn any(self) -> bool {
        self.commands || self.screen
    }
}

impl Default for Access {
    fn default() -> Self {
        Self::ALL
    }
}

/// The screen as it is now: the element list of the app in front, with
/// what a browser shows and what has focus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenUpdate {
    /// Counts the stream's updates from 1.
    pub seq: u64,
    /// The elements, on a table the app keeps, so `Target::Ref` names them.
    pub tree: Tree,
    /// The focused element as a list line names it, such as
    /// `text field "Address and search bar" = "github.com"`.
    #[serde(default)]
    pub focused: Option<String>,
    /// The page's address, when a browser is in front.
    #[serde(default)]
    pub url: Option<String>,
    /// The page in front is still loading.
    #[serde(default)]
    pub loading: bool,
    /// What made the app look again, for the logs.
    #[serde(default)]
    pub noticed: Vec<Noticed>,
    /// A picture of the display in front, taken with the elements, when its
    /// pixels changed since the last update that carried one. `None` from
    /// apps released before pictures were pushed, and when only the
    /// elements changed: the last picture still holds.
    #[serde(default)]
    pub frame: Option<Frame>,
    /// Why the app holds the assistant's next action for the user, while it
    /// does: a server waits for its reply for as long as the app holds it.
    /// `None` from older apps.
    #[serde(default)]
    pub held: Option<Held>,
}

/// Why an app holds the assistant's next action.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::AsRefStr, strum::Display,
)]
#[strum(serialize_all = "snake_case")]
pub enum Held {
    /// The user used the mouse or keyboard: the task waits until they say
    /// to go on.
    Paused,
    /// Something a later app holds for that this one does not know.
    #[serde(other)]
    Other,
}

/// A picture of one display, pushed with a `ScreenUpdate`. Thingy's own
/// windows are left out of it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// Counts the stream's pictures from 1.
    pub seq: u64,
    #[serde(with = "serde_bytes")]
    pub jpeg: Vec<u8>,
    /// The picture's size in pixels.
    pub width: u32,
    pub height: u32,
    /// The display it shows, in global screen points: the points element
    /// lines' `@x,y` centres are in.
    pub display: Display,
}

/// A display's place and size in global screen points.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Frame")
            .field("seq", &self.seq)
            .field("jpeg", &format_args!("{} bytes", self.jpeg.len()))
            .field("width", &self.width)
            .field("height", &self.height)
            .field("display", &self.display)
            .finish()
    }
}

/// What told the app the screen may have changed.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    strum::AsRefStr,
    strum::Display,
)]
#[strum(serialize_all = "snake_case")]
pub enum Noticed {
    /// The stream started.
    Start,
    /// Another app came to the front.
    App,
    /// Another window got focus.
    Window,
    /// Focus moved to another element.
    Focus,
    Title,
    Value,
    Layout,
    /// A page finished loading.
    Loaded,
    /// The pixels changed where accessibility said nothing.
    Pixels,
    /// The app started or stopped holding the assistant's next action.
    Held,
    /// Something a later app notices that this one does not know.
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub id: TabId,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    /// The window's place, frontmost first, from 1.
    pub window: u32,
    /// Its window's active tab.
    #[serde(default)]
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub tab: TabId,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    /// The page's text, one block a line, with each usable element written
    /// in place like `[12] button "Save"`.
    pub text: String,
    /// Text past `max_chars`, or matches past `max`, were left out.
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Screenshot {
    #[serde(with = "serde_bytes")]
    pub jpeg: Vec<u8>,
    /// The image's size in pixels.
    pub width: u32,
    pub height: u32,
    /// The display's size in points.
    pub screen_width: u32,
    pub screen_height: u32,
}

impl fmt::Debug for Screenshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Screenshot")
            .field("jpeg", &format_args!("{} bytes", self.jpeg.len()))
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    /// The frontmost app's name.
    pub app: String,
    /// Its focused window's title, when it has one.
    #[serde(default)]
    pub window: Option<String>,
    /// One element a line, indented by depth, such as
    /// `[12] button "Save"`. Only numbered elements can be clicked.
    pub text: String,
    /// How many elements got an index.
    pub elements: u32,
    /// Elements past `max_elements` were left out.
    pub truncated: bool,
    /// The table it is on the Mac, from apps that keep tables: their lines
    /// carry each element's centre, as in `[12] button "Save" @734,144`, and
    /// `Target::Ref` names their elements. `None` from older apps.
    #[serde(default)]
    pub table: Option<TableId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub app: String,
    /// Empty when the window has no title or Screen Recording is off.
    #[serde(default)]
    pub title: String,
    pub pid: i32,
    /// The frame in screen points.
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Permissions {
    pub screen_recording: bool,
    pub accessibility: bool,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::AsRefStr, strum::IntoStaticStr,
)]
pub enum Permission {
    #[strum(serialize = "Screen Recording")]
    ScreenRecording,
    #[strum(serialize = "Accessibility")]
    Accessibility,
    /// Sending Apple Events to another app, such as Chrome. Only a browser
    /// request reports it missing.
    #[strum(serialize = "Automation")]
    Automation,
    /// Chrome's View > Developer > Allow JavaScript from Apple Events. Only
    /// a browser request reports it missing.
    #[strum(serialize = "Allow JavaScript from Apple Events")]
    ChromeJavaScript,
}
