//! The tools that use the user's Mac through its desktop link (see
//! `crate::app::desktop`): reading its screen, and clicking, typing and
//! opening apps on it. Its tools act without asking unless the user set them
//! to ask; then the turn's first such action asks once, and after they allow
//! it, the rest of the turn acts without asking.

use crate::tools::{
    args::text,
    files::Loaded,
    lasting::{Aim, On, What},
};
use crate::{
    agent::images::Describer,
    app::desktop::{MacError, MacSession},
    apps::kept::ChatFiles,
    apps::permissions::{
        ApprovalPayload, Approved,
        safety::{self, Risk},
    },
    protocol::{
        Approval, ApprovalField,
        desktop::{
            ElementRef, KeyPress, MouseButton, Page, Permission, Reply, Request, Tab, TabId,
            Target, Tree, Window,
        },
    },
};
use async_trait::async_trait;
use flashmind::types::{
    ToolRegistry,
    tool::{Tool, ToolContext, ToolResult},
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fmt::Write,
    future::Future,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// Most elements a look lists.
const MAX_ELEMENTS: u32 = 300;
/// The longer side of a screenshot, in pixels.
const SCREENSHOT_SIDE: u32 = 1440;
/// Lines a scroll moves when the call does not say.
const SCROLL_LINES: i64 = 5;
const MAX_SCROLL_LINES: i64 = 50;
/// The most page text a read of a Chrome tab carries.
pub(crate) const PAGE_CHARS: u32 = 12_000;
/// The most elements a find in a Chrome tab lists.
const FIND_MAX: u32 = 40;

/// The result of every call after the user pressed Stop on the Mac.
pub(crate) const STOPPED: &str = "Not done: the user pressed Stop on their Mac, so Thingy \
     stopped using it. Do not use the Mac again in this turn. Tell them briefly what was done \
     and what was left.";

/// The result of the call the user allowed, which itself did nothing.
pub(crate) const ALLOWED: &str = "The user allowed Thingy to use their Mac for this request; \
     this step was not done yet. The screen may have changed while they answered: call \
     mac_look, then do this step and the rest.";

/// What an acting tool's description adds when the user set it to ask.
const ASKS: &str = "The first action in a turn shows the user a card asking to let Thingy use \
     their Mac for this request; once they allow it, the turn's other actions run without \
     asking.";

/// The progress a call reports each time the Mac says it holds the action
/// for the user, which keeps the turn waiting for them.
const HOLDING: &str = "Waiting: the user took over their Mac and has not said to go on yet.";

/// A reading call's limit. An action has none: the Mac may hold it for the
/// user for as long as they need, and each wait for the Mac has its own limit.
const READ_TIMEOUT_SECS: u64 = 120;

/// A turn's Mac: the session, and what it needs to ask and to see.
pub(crate) struct Mac {
    pub(crate) session: MacSession,
    /// Where screenshots are kept, so the model can send one to the user.
    pub(crate) files: Option<ChatFiles>,
    /// The call the user just allowed, which allows the rest of the turn.
    pub(crate) approved: Approved,
    /// Describes screenshots; `None` when no model here sees images.
    pub(crate) describer: Option<Describer>,
    /// The acting tools that run without asking, as the user's rules say.
    pub(crate) free: HashSet<MacTool>,
    /// Set once the model was told to tell the user how to let Thingy read
    /// Chrome's pages, so it says so once a turn.
    pub(crate) told_chrome_setting: AtomicBool,
    /// The screen the last look read, whose numbers clicks name.
    pub(crate) seen: Mutex<Option<Tree>>,
    /// What was read since the last step, which a card can say what a step acts on by.
    pub(crate) looks: Mutex<Looks>,
    /// Risky steps the user said yes to this turn, by what they risk.
    pub(crate) risks_allowed: Mutex<HashSet<String>>,
}

/// What a turn read of the Mac since its last step there, which can have changed all of it.
#[derive(Default)]
pub(crate) struct Looks {
    screen: Option<Tree>,
    /// Chrome's pages, each with whether it was read as the active tab.
    pages: Vec<(Page, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, strum::IntoStaticStr, strum::EnumString)]
#[strum(ascii_case_insensitive)]
pub(crate) enum MacTool {
    #[strum(serialize = "mac_look")]
    Look,
    #[strum(serialize = "mac_screenshot")]
    Screenshot,
    #[strum(serialize = "mac_click")]
    Click,
    #[strum(serialize = "mac_type")]
    Type,
    #[strum(serialize = "mac_key")]
    Key,
    #[strum(serialize = "mac_scroll")]
    Scroll,
    #[strum(serialize = "mac_open")]
    Open,
    #[strum(serialize = "chrome_tabs")]
    ChromeTabs,
    #[strum(serialize = "chrome_open")]
    ChromeOpen,
    #[strum(serialize = "chrome_read")]
    ChromeRead,
    #[strum(serialize = "chrome_find")]
    ChromeFind,
    #[strum(serialize = "chrome_click")]
    ChromeClick,
    #[strum(serialize = "chrome_type")]
    ChromeType,
}

impl MacTool {
    pub(crate) const ALL: [Self; 13] = [
        Self::Look,
        Self::Screenshot,
        Self::Click,
        Self::Type,
        Self::Key,
        Self::Scroll,
        Self::Open,
        Self::ChromeTabs,
        Self::ChromeOpen,
        Self::ChromeRead,
        Self::ChromeFind,
        Self::ChromeClick,
        Self::ChromeType,
    ];

    /// Whether it changes something on the Mac, rather than only reading it.
    pub(crate) fn acts(self) -> bool {
        !matches!(
            self,
            Self::Look | Self::Screenshot | Self::ChromeTabs | Self::ChromeRead | Self::ChromeFind
        )
    }

    /// Whether it asks the user before the turn's first use: the Chrome tools
    /// never do, by the user's choice.
    pub(crate) fn asks(self) -> bool {
        self.acts() && !self.in_chrome()
    }

    /// Whether it may run at the same time as the other calls of the model's reply, such as
    /// web reads: Chrome's reads do, since a page keeps its element numbers whatever else
    /// runs and the session takes one request at a time. The rest run alone, in order, since
    /// a click names an element of the look before it.
    pub(crate) fn runs_alongside(self) -> bool {
        self.in_chrome() && !self.acts()
    }

    /// Whether it works in Chrome's pages rather than on the screen.
    pub(crate) fn in_chrome(self) -> bool {
        matches!(
            self,
            Self::ChromeTabs
                | Self::ChromeOpen
                | Self::ChromeRead
                | Self::ChromeFind
                | Self::ChromeClick
                | Self::ChromeType
        )
    }

    /// What the tool does, as Settings lists it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            MacTool::Look => "Read the screen",
            MacTool::Screenshot => "Take screenshots",
            MacTool::Click => "Click",
            MacTool::Type => "Type",
            MacTool::Key => "Press keys",
            MacTool::Scroll => "Scroll",
            MacTool::Open => "Open apps and links",
            MacTool::ChromeTabs => "List Chrome tabs",
            MacTool::ChromeOpen => "Open pages in Chrome",
            MacTool::ChromeRead => "Read Chrome pages",
            MacTool::ChromeFind => "Find on Chrome pages",
            MacTool::ChromeClick => "Click in Chrome",
            MacTool::ChromeType => "Type in Chrome",
        }
    }

    /// What the tool does, as the model reads it.
    fn describe(self) -> &'static str {
        match self {
            MacTool::Look => {
                "Read the user's Mac: the frontmost app's window as a list of numbered elements \
                 (buttons, fields, text, menus), then the windows on screen. Click or scroll an \
                 element by its number; the numbers change after each look. Look again only when \
                 the next step needs new numbers, not to check that a step worked."
            }
            MacTool::Screenshot => {
                "Take a screenshot of the user's Mac and get a description of it with the pixel \
                 positions of what can be clicked, and the image size. Use it only when mac_look \
                 lacks what you need, such as a picture, a canvas or a web page that lists \
                 nothing. Points given to mac_click and mac_scroll are in this screenshot's \
                 pixels."
            }
            MacTool::Click => {
                "Click on the user's Mac: an element by its number from the last mac_look, or \
                 a point (x, y) in the last screenshot's pixels. It says what it clicked."
            }
            MacTool::Type => {
                "Type text on the user's Mac into whatever has focus; click the field first. \
                 Use mac_key for Return, Tab or shortcuts."
            }
            MacTool::Key => {
                "Press a key or shortcut on the user's Mac, written like cmd+shift+t, return, \
                 tab, escape, space, left or f5."
            }
            MacTool::Scroll => {
                "Scroll on the user's Mac, over an element from the last mac_look or a point \
                 in the last screenshot, else where the pointer is."
            }
            MacTool::Open => {
                "Open an app on the user's Mac by name (Safari) or bundle id (com.apple.Notes) \
                 and bring it to the front, or open a web page by its address \
                 (https://github.com/notifications) in the default browser. Open a page by its \
                 address instead of clicking or typing in the browser."
            }
            MacTool::ChromeTabs => {
                "List the tabs open in Chrome on the user's Mac: each tab's id, window, title and \
                 address, and which tab is active. Pass a tab's id to the other chrome_ tools. \
                 When the user links a page or asks about the page they are on, look here \
                 first: reading it in Chrome beats web_scrape."
            }
            MacTool::ChromeOpen => {
                "Open a web address in Chrome on the user's Mac, in a new tab or in the tab \
                 given, and get the tab's id. Chrome stays where it is on screen."
            }
            MacTool::ChromeRead => {
                "Read a page in Chrome on the user's Mac by its content, not its pixels: the \
                 page's text with every link, button and field written in place as [12] button \
                 \"Save\". Use the numbers with chrome_click and chrome_type; an element keeps \
                 its number while the page shows it. Reads the active tab unless given one. \
                 It reads the page as the user sees it, including single-page apps and pages \
                 behind their login, so prefer it to web_scrape for a page open in Chrome."
            }
            MacTool::ChromeFind => {
                "Find elements in a Chrome tab on the user's Mac with a CSS selector, such as \
                 \"a.notification-list-item-link\" or \"input[type=search]\", and get their \
                 text and numbers for chrome_click and chrome_type."
            }
            MacTool::ChromeClick => {
                "Click an element of a Chrome page on the user's Mac by its number from \
                 chrome_read or chrome_find. The tab does not need to be in front."
            }
            MacTool::ChromeType => {
                "Put text in a field of a Chrome page on the user's Mac by its number from \
                 chrome_read or chrome_find, replacing what it held; submit presses Return \
                 after it. Never type a password."
            }
        }
    }
}

/// Registers the Mac tools for a turn; only the reading ones unless it may `act`.
pub(crate) fn register(registry: &mut ToolRegistry, mac: &Arc<Mac>, act: bool) {
    for kind in MacTool::ALL {
        if act || !kind.acts() {
            // What to stop for before acting is in the system prompt's screen part.
            let description = match (kind.acts(), kind.asks() && !mac.free.contains(&kind)) {
                (true, true) => format!("{} {ASKS}", kind.describe()),
                _ => kind.describe().to_owned(),
            };
            registry.register(Arc::new(MacCall {
                kind,
                description,
                mac: mac.clone(),
            }));
        }
    }
}

/// The card's fields for an acting call: what the turn is for, when known, and its first step.
pub(crate) fn approval_fields(goal: &str, tool: &str, args: &Value) -> Vec<ApprovalField> {
    let mut fields = Vec::new();

    if !goal.is_empty() {
        fields.push(ApprovalField {
            label: "For".to_owned(),
            value: goal.to_owned(),
            item: None,
            email: None,
        });
    }

    if let Ok(kind) = tool.parse::<MacTool>()
        && let Ok(request) = request(kind, args)
    {
        fields.push(ApprovalField {
            label: "First step".to_owned(),
            value: step(&request),
            item: None,
            email: None,
        });
    }

    fields
}

/// The card's action and app.
pub(crate) const APP_NAME: &str = "Mac";
pub(crate) const ACTION: &str = "use your Mac";

struct MacCall {
    kind: MacTool,
    description: String,
    mac: Arc<Mac>,
}

#[async_trait]
impl Tool for MacCall {
    fn name(&self) -> &str {
        Into::<&'static str>::into(self.kind)
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        let target = json!({
            "element": {
                "type": "integer",
                "minimum": 0,
                "description": "An element's number from the last mac_look."
            },
            "x": { "type": "number", "description": "A point's x in the last screenshot's pixels." },
            "y": { "type": "number", "description": "A point's y in the last screenshot's pixels." }
        });
        let with_target = |extra: Value| {
            let mut properties = target.clone();

            if let (Some(properties), Value::Object(extra)) = (properties.as_object_mut(), extra) {
                properties.extend(extra);
            }

            properties
        };

        match self.kind {
            MacTool::Look => json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
            MacTool::Screenshot => json!({
                "type": "object",
                "properties": {
                    "looking_for": {
                        "type": "string",
                        "description": "What you need to find on screen, such as \"the Send button\"."
                    }
                },
                "additionalProperties": false
            }),
            MacTool::Click => json!({
                "type": "object",
                "properties": with_target(json!({
                    "button": { "type": "string", "enum": ["left", "right"] },
                    "double": { "type": "boolean", "description": "A double click." }
                })),
                "additionalProperties": false
            }),
            MacTool::Type => json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string" }
                },
                "required": ["text"],
                "additionalProperties": false
            }),
            MacTool::Key => json!({
                "type": "object",
                "properties": {
                    "keys": { "type": "string", "description": "Such as cmd+t or return." }
                },
                "required": ["keys"],
                "additionalProperties": false
            }),
            MacTool::Scroll => json!({
                "type": "object",
                "properties": with_target(json!({
                    "direction": { "type": "string", "enum": ["up", "down", "left", "right"] },
                    "lines": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_SCROLL_LINES,
                        "description": "How far, in lines. Default 5."
                    }
                })),
                "required": ["direction"],
                "additionalProperties": false
            }),
            MacTool::Open => json!({
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "description": "An app's name or bundle id, or a URL."
                    }
                },
                "required": ["target"],
                "additionalProperties": false
            }),
            MacTool::ChromeTabs => json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
            _ => chrome_parameters(self.kind),
        }
    }

    fn concurrent(&self) -> bool {
        self.kind.runs_alongside()
    }

    fn timeout_secs(&self) -> Option<u64> {
        (!self.kind.acts()).then_some(READ_TIMEOUT_SECS)
    }

    fn humanize(&self, args: &Value) -> String {
        match request(self.kind, args) {
            Ok(Request::Tree { .. }) => "Looking at the Mac".to_owned(),
            Ok(Request::Screenshot { .. }) => "Taking a screenshot of the Mac".to_owned(),
            Ok(Request::BrowserTabs {}) => "Looking at Chrome's tabs".to_owned(),
            Ok(Request::BrowserRead { .. }) => "Reading the page in Chrome".to_owned(),
            Ok(Request::BrowserFind { .. }) => "Looking through the page in Chrome".to_owned(),
            Ok(request) if self.kind.in_chrome() => format!("In Chrome: {}", step(&request)),
            Ok(request) => format!("On the Mac: {}", step(&request)),
            Err(_) => "Using the Mac".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let request = match request(self.kind, &ctx.args) {
            Ok(request) => request,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let mac = &self.mac;

        let risk = mac.risk(&request);

        if let Some(Risk::Blocked(why)) = &risk {
            log::info!("refused a step on the Mac: {why}");
            return Ok(ToolResult::failure(
                id,
                format!(
                    "Not done: {why}. Thingy never does this. Tell the user, and do not try \
                     another way."
                ),
            ));
        }

        let confirm = match &risk {
            Some(Risk::Confirm(why)) if !mac.risk_allowed(why) => Some(why.clone()),
            _ => None,
        };

        // The call the user allowed runs on resuming, after they answered on some screen,
        // in a new session whose element numbers are not yet known: it only allows.
        if self.kind.asks() && mac.approved.take(self.name(), id, &ctx.args).is_some() {
            mac.session.allow();

            if let Some(why) = confirm {
                mac.allow_risk(why);
            }

            return Ok(ToolResult::success(id, ALLOWED));
        }

        // A step that deletes or pays asks even in a turn allowed to act.
        let asks = !mac.free.contains(&self.kind) && !mac.session.allowed();

        if self.kind.asks() && (asks || confirm.is_some()) {
            let mut fields = approval_fields(mac.session.goal(), self.name(), &ctx.args);

            if let Some(why) = confirm {
                fields.push(ApprovalField {
                    label: "Asks because".to_owned(),
                    value: why,
                    item: None,
                    email: None,
                });
            }

            let approval = Approval {
                app: APP_NAME.to_owned(),
                action: ACTION.to_owned(),
                fields,
                arguments: String::new(),
            };
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload { approval }),
            ));
        }

        if self.kind.acts() {
            *crate::lock(&mac.looks) = Looks::default();
        }

        let work = async {
            match self.kind {
                MacTool::Look => look(mac, id).await,
                MacTool::Screenshot => screenshot(mac, id, text(&ctx.args, "looking_for")).await,
                _ if self.kind.in_chrome() => chrome(mac, id, &request).await,
                _ => match mac.session.ask(&request).await {
                    Ok(Reply::Done { detail }) if detail.trim().is_empty() => {
                        ToolResult::success(id, "Done.")
                    }
                    Ok(Reply::Done { detail }) => ToolResult::success(id, detail),
                    Ok(reply) => other(mac, id, reply),
                    Err(e) => failed(id, e),
                },
            }
        };

        Ok(telling_holdings(&mac.session, &ctx, work).await)
    }
}

impl Mac {
    /// What the step `kind` with `args` acts on, for its card, or why the last look cannot say.
    /// `None` when `args` say it all.
    pub(crate) async fn aim(&self, kind: MacTool, args: &Value) -> Result<Option<Aim>, String> {
        let request = request(kind, args)?;

        match &request {
            Request::BrowserClick { tab, element } | Request::BrowserType { tab, element, .. } => {
                self.aim_in_chrome(*tab, *element).await.map(Some)
            }
            Request::Open { .. } => Ok(None),
            _ => self.aim_on_screen(&request).await.map(Some),
        }
    }

    /// What the last look has for `request`, when the screen is still so.
    async fn aim_on_screen(&self, request: &Request) -> Result<Aim, String> {
        let again = "look again with mac_look";
        let last = crate::lock(&self.looks).screen.clone();
        let last =
            last.ok_or_else(|| format!("the screen was not read since the last step: {again}"))?;
        let aim = aim_in(&last, request)?;

        // The user, or an app, can have changed it. The numbers name this look from here on, and
        // the one that matters is the same in both.
        let look = Request::Tree {
            max_elements: MAX_ELEMENTS,
        };
        let now = match self.ask_again(&look, again).await? {
            Reply::Tree(now) => aim_in(&now, request).ok(),
            _ => return Err(format!("the Mac did not say what is there: {again}")),
        };

        match now.is_some_and(|now| now.is(&aim)) {
            true => Ok(aim),
            false => Err(format!("the screen is not as you read it: {again}")),
        }
    }

    /// What the Mac answers a look before a step; why it does not, with `again`, which says how
    /// to look.
    async fn ask_again(&self, request: &Request, again: &str) -> Result<Reply, String> {
        match self.session.ask(request).await {
            Ok(Reply::Failed { reason, .. }) => Err(format!("{reason}: {again}")),
            Ok(reply) => Ok(reply),
            Err(MacError::Stopped) => Err(STOPPED.to_owned()),
            Err(MacError::Lost(reason)) => Err(format!("{reason}: {again}")),
        }
    }

    /// Asks the page itself for the element, as its text can hold what looks like one.
    async fn aim_in_chrome(&self, tab: Option<TabId>, element: ElementRef) -> Result<Aim, String> {
        let again = "look again with chrome_read";
        let read: Vec<Page> = crate::lock(&self.looks)
            .pages
            .iter()
            .filter(|(page, active)| tab.map_or(*active, |tab| tab == page.tab))
            .map(|(page, _)| page.clone())
            .collect();
        let Some(tab) = read.last().map(|page| page.tab) else {
            return Err(format!(
                "this tab was not read since the last step: {again}"
            ));
        };

        let find = Request::BrowserFind {
            tab: Some(tab),
            selector: format!("[{ELEMENT_NUMBER}=\"{element}\"]"),
            max: 2,
        };
        let Reply::Page(now) = self.ask_again(&find, again).await? else {
            return Err(format!("the Mac did not say what is there: {again}"));
        };
        let mut lines = now.text.lines();
        let line = lines
            .next()
            .filter(|line| line.starts_with(&format!("[{element}]")) && lines.next().is_none())
            .ok_or_else(|| format!("element {element} is not on the page now: {again}"))?;
        let was_read = read.iter().any(|page| {
            page.tab == tab && page.url == now.url && page.text.contains(to_name_end(line))
        });

        if !was_read {
            return Err(format!("the page is not as you read it: {again}"));
        }

        Ok(Aim {
            what: What::Element(words(line).to_owned()),
            line: String::new(),
            on: On::Page {
                title: now.title,
                address: now.url,
                tab: Some(tab),
            },
        })
    }

    /// What `request` risks, from the screen the last look read.
    fn risk(&self, request: &Request) -> Option<Risk> {
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let app = seen.as_ref().map(|tree| tree.app.as_str());

        match request {
            Request::Type { text } => safety::typing(text, app),
            Request::Key { press } => safety::key(press, app),
            Request::Click {
                target: Target::Element { index },
                ..
            } => {
                let tree = seen.as_ref()?;
                let name = tree
                    .text
                    .lines()
                    .filter_map(crate::agent::planner::element)
                    .find(|(number, _, _)| number == index)
                    .map(|(_, _, name)| name)?;
                safety::click(&name)
            }
            _ => None,
        }
    }

    fn risk_allowed(&self, why: &str) -> bool {
        self.risks_allowed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(why)
    }

    fn allow_risk(&self, why: String) {
        self.risks_allowed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(why);
    }
}

/// Runs `work`, reporting progress each time the Mac says it holds the
/// action for the user, so the turn knows the call still waits.
async fn telling_holdings<T>(
    session: &MacSession,
    ctx: &ToolContext<'_>,
    work: impl Future<Output = T>,
) -> T {
    let mut holdings = session.holdings();
    holdings.mark_unchanged();
    tokio::pin!(work);

    loop {
        tokio::select! {
            done = &mut work => return done,
            Ok(()) = holdings.changed() => ctx.progress(HOLDING),
        }
    }
}

/// The request a call makes, or why its arguments do not make one.
fn request(kind: MacTool, args: &Value) -> Result<Request, String> {
    Ok(match kind {
        MacTool::Look => Request::Tree {
            max_elements: MAX_ELEMENTS,
        },
        MacTool::Screenshot => Request::Screenshot {
            max_side: SCREENSHOT_SIDE,
        },
        MacTool::Click => Request::Click {
            target: target(args)?.ok_or("Give an element number, or x and y.")?,
            button: match text(args, "button") {
                Some("right") => MouseButton::Right,
                _ => MouseButton::Left,
            },
            count: if args.get("double").and_then(Value::as_bool) == Some(true) {
                2
            } else {
                1
            },
        },
        MacTool::Type => Request::Type {
            text: args
                .get("text")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .ok_or("Give the text to type.")?
                .to_owned(),
        },
        MacTool::Key => Request::Key {
            press: text(args, "keys")
                .ok_or("Give the keys to press, such as cmd+t.")?
                .parse::<KeyPress>()?,
        },
        MacTool::Scroll => {
            let lines = args
                .get("lines")
                .and_then(Value::as_i64)
                .unwrap_or(SCROLL_LINES)
                .clamp(1, MAX_SCROLL_LINES);
            // Clamped above, so it fits.
            let lines = i32::try_from(lines).unwrap_or(5);
            let (dx, dy) = match text(args, "direction") {
                Some("up") => (0, -lines),
                Some("down") => (0, lines),
                Some("left") => (-lines, 0),
                Some("right") => (lines, 0),
                _ => return Err("Give a direction: up, down, left or right.".to_owned()),
            };
            Request::Scroll {
                at: target(args)?,
                dx,
                dy,
            }
        }
        MacTool::Open => Request::Open {
            target: open_target(
                text(args, "target").ok_or("Give an app's name or bundle id, or a URL.")?,
            ),
        },
        MacTool::ChromeTabs => Request::BrowserTabs {},
        MacTool::ChromeOpen => Request::BrowserOpen {
            url: web_address(text(args, "url").ok_or("Give the web address to open.")?)?,
            tab: tab(args)?,
        },
        MacTool::ChromeRead => Request::BrowserRead {
            tab: tab(args)?,
            max_chars: PAGE_CHARS,
        },
        MacTool::ChromeFind => Request::BrowserFind {
            tab: tab(args)?,
            selector: text(args, "selector")
                .ok_or("Give a CSS selector, such as \"a[href*=pull]\".")?
                .to_owned(),
            max: FIND_MAX,
        },
        MacTool::ChromeClick => Request::BrowserClick {
            tab: tab(args)?,
            element: element_ref(args)?,
        },
        MacTool::ChromeType => Request::BrowserType {
            tab: tab(args)?,
            element: element_ref(args)?,
            text: args
                .get("text")
                .and_then(Value::as_str)
                .ok_or("Give the text to put in the field.")?
                .to_owned(),
            submit: args.get("submit").and_then(Value::as_bool) == Some(true),
        },
    })
}

/// Top-level domains that make a bare host, such as `github.com`, a web address.
const WEB_ENDINGS: [&str; 10] = [
    "com", "org", "net", "io", "dev", "app", "ai", "co", "me", "edu",
];

/// What `mac_open` hands the Mac: a web address without its scheme, such as
/// `github.com/notifications` or `www.example.org`, gets `https://`, since the
/// Mac would look for an app by that name. App names and bundle ids, such as
/// `Safari` or `com.apple.Notes`, stay as they are.
fn open_target(target: &str) -> String {
    let target = target.trim();
    let host = target.split('/').next().unwrap_or_default();
    let labels: Vec<&str> = host.split('.').collect();
    // A bundle id reads backwards, `com.apple.Notes`; a bare host ends in its top-level domain.
    let bare_host = match (labels.first(), labels.last()) {
        (Some(first), Some(last)) if labels.len() > 1 => {
            WEB_ENDINGS.contains(last) && !WEB_ENDINGS.contains(first)
        }
        _ => false,
    };
    let web = !target.contains("://")
        && !target.contains(char::is_whitespace)
        && host.contains('.')
        && (target.contains('/') || host.starts_with("www.") || bare_host);

    match web {
        true => format!("https://{target}"),
        false => target.to_owned(),
    }
}

/// The arguments of a Chrome tool that works in a tab.
fn chrome_parameters(kind: MacTool) -> Value {
    let mut properties = json!({
        "tab": {
            "type": "integer",
            "description": "A tab's id from chrome_tabs or chrome_open. Default: the front \
                window's active tab."
        }
    });
    let element = json!({
        "type": "integer",
        "minimum": 0,
        "description": "An element's number from chrome_read or chrome_find."
    });
    let (extra, required) = match kind {
        MacTool::ChromeOpen => (
            json!({
                "url": { "type": "string", "description": "The full address, such as https://github.com/notifications." },
                "tab": { "type": "integer", "description": "A tab's id to open it in. Default: a new tab." }
            }),
            vec!["url"],
        ),
        MacTool::ChromeFind => (
            json!({ "selector": { "type": "string", "description": "A CSS selector." } }),
            vec!["selector"],
        ),
        MacTool::ChromeClick => (json!({ "element": element }), vec!["element"]),
        MacTool::ChromeType => (
            json!({
                "element": element,
                "text": { "type": "string" },
                "submit": { "type": "boolean", "description": "Press Return after typing." }
            }),
            vec!["element", "text"],
        ),
        _ => (json!({}), Vec::new()),
    };

    if let (Some(properties), Value::Object(extra)) = (properties.as_object_mut(), extra) {
        properties.extend(extra);
    }

    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

/// The tab a call names, if any.
fn tab(args: &Value) -> Result<Option<TabId>, String> {
    match args.get("tab").filter(|value| !value.is_null()) {
        None => Ok(None),
        Some(value) => value
            .as_i64()
            .map(|id| Some(TabId(id)))
            .ok_or_else(|| "A tab is an id from chrome_tabs.".to_owned()),
    }
}

fn element_ref(args: &Value) -> Result<ElementRef, String> {
    args.get("element")
        .and_then(Value::as_u64)
        .and_then(|index| u32::try_from(index).ok())
        .map(ElementRef)
        .ok_or_else(|| "Give an element's number from chrome_read or chrome_find.".to_owned())
}

/// `address` with `https://` when it has no scheme; only web addresses go to Chrome.
pub(crate) fn web_address(address: &str) -> Result<String, String> {
    let address = address.trim();
    let full = match address.split_once("://") {
        Some(_) => address.to_owned(),
        None => format!("https://{address}"),
    };

    match url::Url::parse(&full) {
        Ok(url) if matches!(url.scheme(), "http" | "https") && url.host().is_some() => {
            Ok(url.into())
        }
        _ => Err(format!("{address} is not a web address.")),
    }
}

/// The attribute in which the desktop keeps an element's number on a page.
const ELEMENT_NUMBER: &str = "data-thingy-ref";

/// What `screen` has for the step `request`: the element it clicks, else what has the focus.
fn aim_in(screen: &Tree, request: &Request) -> Result<Aim, String> {
    let again = "look again with mac_look";
    let mut lines = screen.text.lines();
    let (what, line) = match request {
        Request::Click {
            target: Target::Element { index },
            ..
        } => {
            let is_it = |line: &&str| {
                crate::agent::planner::element(line).is_some_and(|(number, ..)| number == *index)
            };
            let line = lines
                .find(is_it)
                .ok_or_else(|| format!("the last look has no element {index}: {again}"))?;
            (What::Element(words(line).to_owned()), line)
        }
        Request::Click { .. } => {
            return Err(format!(
                "a point does not say what is there: {again}, and click an element by its number"
            ));
        }
        _ => {
            // The innermost comes last. A name is in quotes, so it cannot end a line like this.
            let (line, focused) = lines
                .filter_map(|line| Some((line, words(line).strip_suffix(" (focused)")?)))
                .next_back()
                .ok_or_else(|| {
                    format!(
                        "the Mac does not say what has the focus: click the field or the button \
                         itself, or {again}"
                    )
                })?;
            (What::Focus(Some(focused.to_owned())), line)
        }
    };
    let window = screen.window.as_deref().unwrap_or_default().trim();
    let window = match window.is_empty() {
        true => screen.app.clone(),
        false => format!("{}: {window}", screen.app),
    };

    Ok(Aim {
        what,
        line: line.trim().to_owned(),
        on: On::Window(window),
    })
}

/// An element's `line` without its number and its place on the screen.
fn words(line: &str) -> &str {
    let line = line.trim();
    let words = match crate::agent::planner::element(line) {
        Some(_) => line.split_once(']').map_or(line, |(_, words)| words).trim(),
        None => line,
    };

    match words.rsplit_once(" @") {
        Some((words, at))
            if at
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, ',' | '-')) =>
        {
            words
        }
        _ => words,
    }
}

/// An element's `line` up to the end of its first name in quotes, as a page's text has it too.
fn to_name_end(line: &str) -> &str {
    let mut quotes = line.match_indices('"');
    quotes
        .nth(1)
        .map_or(line, |(at, quote)| &line[..at + quote.len()])
}

/// Where a call points: an element, a point, or nowhere in particular.
fn target(args: &Value) -> Result<Option<Target>, String> {
    if let Some(element) = args.get("element").filter(|value| !value.is_null()) {
        let index = element
            .as_u64()
            .and_then(|index| u32::try_from(index).ok())
            .ok_or("An element is a number from the last mac_look.")?;
        return Ok(Some(Target::Element { index }));
    }

    match (
        args.get("x").and_then(Value::as_f64),
        args.get("y").and_then(Value::as_f64),
    ) {
        (Some(x), Some(y)) => Ok(Some(Target::Point { x, y })),
        (None, None) => Ok(None),
        _ => Err("A point needs both x and y.".to_owned()),
    }
}

/// One action in a few words, as the card and the chat show it.
fn step(request: &Request) -> String {
    let at = |target: &Target| match target {
        Target::Element { index } | Target::Ref { index, .. } => format!("element {index}"),
        Target::Point { x, y } => format!("({x:.0}, {y:.0})"),
    };

    match request {
        Request::Click {
            target,
            button,
            count,
        } => {
            let how = match (button, count) {
                (MouseButton::Right, _) => "right-click",
                (MouseButton::Left, 2) => "double-click",
                _ => "click",
            };
            format!("{how} {}", at(target))
        }
        Request::Type { text } => {
            format!("type \"{}\"", crate::apps::permissions::shorten(text, 80))
        }
        Request::Key { press } => format!("press {press}"),
        Request::Scroll { at: place, dx, dy } => {
            let way = match (dx.signum(), dy.signum()) {
                (_, 1) => "down",
                (_, -1) => "up",
                (1, _) => "right",
                _ => "left",
            };
            match place {
                Some(place) => format!("scroll {way} at {}", at(place)),
                None => format!("scroll {way}"),
            }
        }
        Request::Open { target } => format!("open {target}"),
        Request::Tree { .. } => "look at the screen".to_owned(),
        Request::Screenshot { .. } => "take a screenshot".to_owned(),
        Request::BrowserTabs {} => "list Chrome's tabs".to_owned(),
        Request::BrowserOpen { url, tab: None } => format!("open {url} in a new tab"),
        Request::BrowserOpen {
            url,
            tab: Some(tab),
        } => format!("open {url} in tab {tab}"),
        Request::BrowserRead { .. } => "read the page".to_owned(),
        Request::BrowserFind { selector, .. } => format!("find {selector}"),
        Request::BrowserClick { element, .. } => format!("click element {element}"),
        Request::BrowserType {
            element,
            text,
            submit,
            ..
        } => {
            let text = crate::apps::permissions::shorten(text, 80);
            match submit {
                true => format!("type \"{text}\" in element {element} and press Return"),
                false => format!("type \"{text}\" in element {element}"),
            }
        }
        _ => "use the Mac".to_owned(),
    }
}

/// A Chrome request's result as the model reads it.
async fn chrome(mac: &Mac, id: &str, request: &Request) -> ToolResult {
    match mac.session.ask(request).await {
        Ok(Reply::Tabs { tabs }) => ToolResult::success(id, tabs_text(&tabs)),
        Ok(Reply::Page(page)) => {
            let text = page_text(&page);
            let active = matches!(
                request,
                Request::BrowserRead { tab: None, .. } | Request::BrowserFind { tab: None, .. }
            );
            crate::lock(&mac.looks).pages.push((page, active));
            ToolResult::success(id, text)
        }
        Ok(Reply::Done { detail }) if detail.trim().is_empty() => ToolResult::success(id, "Done."),
        Ok(Reply::Done { detail }) => ToolResult::success(id, detail),
        Ok(reply) => other(mac, id, reply),
        Err(MacError::Lost(reason)) => ToolResult::failure(
            id,
            format!(
                "Could not use Chrome on the user's Mac: {reason}\nIf Thingy on the Mac was not \
                 updated lately, it may not know Chrome's pages yet: use mac_look instead, and \
                 suggest the user updates Thingy."
            ),
        ),
        Err(e) => failed(id, e),
    }
}

fn tabs_text(tabs: &[Tab]) -> String {
    if tabs.is_empty() {
        return "Chrome has no tabs open.".to_owned();
    }

    let mut text = "Chrome's tabs, front window first:".to_owned();

    for tab in tabs {
        let active = if tab.active { ", active" } else { "" };
        let _ = write!(
            text,
            "\n- tab {} (window {}{active}): \"{}\" {}",
            tab.id, tab.window, tab.title, tab.url
        );
    }

    text
}

pub(crate) fn page_text(page: &Page) -> String {
    let mut text = format!(
        "Tab {}: \"{}\" {}\n{}",
        page.tab,
        page.title,
        page.url,
        page.text.trim_end()
    );

    if page.truncated {
        text.push_str(
            "\n(The rest was left out. Use chrome_find with a selector to reach what is not here.)",
        );
    }

    text
}

/// The frontmost app's elements, then the windows on screen.
async fn look(mac: &Mac, id: &str) -> ToolResult {
    let tree = match mac
        .session
        .ask(&Request::Tree {
            max_elements: MAX_ELEMENTS,
        })
        .await
    {
        Ok(Reply::Tree(tree)) => {
            let text = tree_text(&tree);
            crate::lock(&mac.looks).screen = Some(tree.clone());
            *mac.seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(tree);
            text
        }
        Ok(reply) => return other(mac, id, reply),
        Err(e) => return failed(id, e),
    };
    let windows = match mac.session.ask(&Request::Windows {}).await {
        Ok(Reply::Windows { windows }) => windows_text(&windows),
        Ok(Reply::Failed { reason, .. }) => format!("The windows could not be listed: {reason}"),
        Ok(reply) => return other(mac, id, reply),
        Err(e) => return failed(id, e),
    };
    ToolResult::success(id, format!("{tree}\n\n{windows}"))
}

fn tree_text(tree: &Tree) -> String {
    let mut text = format!("Frontmost app: {}", tree.app);

    if let Some(window) = tree.window.as_deref().filter(|window| !window.is_empty()) {
        let _ = write!(text, ", window \"{window}\"");
    }

    let _ = write!(text, "\n{}", tree.text.trim_end());

    if tree.truncated {
        let _ = write!(
            text,
            "\n(Only the first {} elements are listed. For a web page in Chrome use \
             chrome_read; take a screenshot only when neither lists what you need.)",
            tree.elements
        );
    }

    text
}

fn windows_text(windows: &[Window]) -> String {
    if windows.is_empty() {
        return "No windows are on screen.".to_owned();
    }

    let mut text = "Windows, frontmost first:".to_owned();

    for window in windows {
        let _ = write!(text, "\n- {}", window.app);

        if !window.title.is_empty() {
            let _ = write!(text, ": \"{}\"", window.title);
        }

        let _ = write!(
            text,
            " at ({}, {}), {}x{} points",
            window.x, window.y, window.width, window.height
        );
    }

    text
}

/// A screenshot, described by the vision model, with its size for clicking points in it.
async fn screenshot(mac: &Mac, id: &str, focus: Option<&str>) -> ToolResult {
    let Some(describer) = &mac.describer else {
        return ToolResult::failure(
            id,
            "No model here can read screenshots. Use mac_look instead.",
        );
    };
    let shot = match mac
        .session
        .ask(&Request::Screenshot {
            max_side: SCREENSHOT_SIDE,
        })
        .await
    {
        Ok(Reply::Screenshot(shot)) => shot,
        Ok(reply) => return other(mac, id, reply),
        Err(e) => return failed(id, e),
    };

    match describer
        .describe_screen(
            &shot.jpeg,
            (shot.width, shot.height),
            mac.session.goal(),
            focus,
        )
        .await
    {
        Ok(description) => {
            let kept = match &mac.files {
                Some(files) => files
                    .keep(Loaded {
                        name: "screenshot.jpg".to_owned(),
                        mime: Some("image/jpeg".to_owned()),
                        data: shot.jpeg,
                    })
                    .await
                    .map(|line| format!("\n{line}"))
                    .unwrap_or_default(),
                None => String::new(),
            };
            ToolResult::success(
                id,
                format!(
                    "Screenshot: {} by {} pixels; points for mac_click and mac_scroll are in \
                     these pixels.\n{description}{kept}",
                    shot.width, shot.height
                ),
            )
        }
        Err(e) => ToolResult::failure(
            id,
            format!("The screenshot could not be read ({e}). Use mac_look instead."),
        ),
    }
}

/// The result for a reply the call did not expect: a failure says why.
fn other(mac: &Mac, id: &str, reply: Reply) -> ToolResult {
    match reply {
        Reply::Failed {
            reason,
            missing: Some(Permission::ChromeJavaScript),
        } => {
            let told = mac.told_chrome_setting.swap(true, Ordering::Relaxed);
            ToolResult::failure(id, format!("{reason}\n{}", chrome_setting_text(told)))
        }
        Reply::Failed {
            reason,
            missing: Some(missing),
        } => ToolResult::failure(id, format!("{reason}\n{}", missing_text(missing))),
        Reply::Failed { reason, .. } => ToolResult::failure(id, reason),
        _ => ToolResult::failure(id, "The Mac answered with something unexpected."),
    }
}

/// What the model does when Chrome's pages cannot be read: tell the user
/// how to turn reading on, once, and do the task with the Mac tools anyway.
/// `told` says it was told before in this turn.
fn chrome_setting_text(told: bool) -> &'static str {
    if told {
        "Chrome's pages still cannot be read. You already told the user how to turn it on: \
         do not say it again. Do the task with mac_look, mac_screenshot, mac_click and \
         mac_type."
    } else {
        "Chrome does not let Thingy read its pages. In your reply, tell the user once that \
         they can turn it on in Chrome's menu bar with View > Developer > Allow JavaScript \
         from Apple Events. Do not wait for them: do the task now with mac_look, \
         mac_screenshot, mac_click and mac_type, which work without it."
    }
}

fn missing_text(missing: Permission) -> String {
    let name: &'static str = missing.into();

    match missing {
        Permission::Automation => "macOS does not let Thingy control Chrome. Ask the user to \
             turn on Google Chrome under Thingy in System Settings, Privacy & Security, \
             Automation, then try again. Use mac_look meanwhile."
            .to_owned(),
        _ => format!(
            "Thingy on the Mac needs the {name} permission. Ask the user to turn it on for \
             Thingy in System Settings, under Privacy & Security, {name}, then try again."
        ),
    }
}

fn failed(id: &str, error: MacError) -> ToolResult {
    match error {
        MacError::Stopped => ToolResult::success(id, STOPPED),
        MacError::Lost(reason) => {
            ToolResult::failure(id, format!("Could not use the user's Mac: {reason}"))
        }
    }
}
