//! `browser_…`: the browser on the server (`crate::browser`), with sign-ins
//! of its own that stay. The user sees it live in the app and signs in
//! there themselves.
//!
//! Like the `chrome_` tools it runs without asking; the prompt says what to
//! stop for. In a run that another person's text can speak through each step
//! and each address asks, see `tools::lasting`. A turn nobody watches only opens and reads pages.

use super::{
    connect::keep_alive,
    devices::mac::web_address,
    lasting::{Aim, On, What},
};
use crate::{
    app::{
        App,
        choices::{Chosen, NoAnswer},
    },
    browser::Browser,
    protocol::{ChoiceAsk, ChoiceOption},
};
use async_trait::async_trait;
use flashmind::types::{
    ToolRegistry,
    tool::{Tool, ToolContext, ToolResult},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// The most text one read returns.
const PAGE_CHARS: usize = 12_000;
/// How long a sign-in waits for the user, and a step for the user to give
/// the browser back.
const WAIT: Duration = Duration::from_secs(10 * 60);
const MAX_SITE_CHARS: usize = 60;
/// The longest text one step types, and the longest name of a key.
const MAX_TEXT_CHARS: usize = 20_000;
const MAX_KEY_CHARS: usize = 40;
const DONE: &str = "I signed in";
const NOT_NOW: &str = "Not now";

/// What the browser tools do.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr, strum::EnumIter,
)]
pub(crate) enum BrowserTool {
    #[strum(serialize = "browser_open")]
    Open,
    #[strum(serialize = "browser_read")]
    Read,
    #[strum(serialize = "browser_click")]
    Click,
    #[strum(serialize = "browser_type")]
    Type,
    #[strum(serialize = "browser_select")]
    Select,
    #[strum(serialize = "browser_key")]
    Key,
    #[strum(serialize = "browser_scroll")]
    Scroll,
    #[strum(serialize = "browser_sign_in")]
    SignIn,
}

impl BrowserTool {
    /// Whether it may change something on the page.
    fn acts(self) -> bool {
        !matches!(self, Self::Open | Self::Read)
    }

    fn describe(self) -> &'static str {
        match self {
            Self::Open => {
                "Open a web address in your own browser on the server, which stays signed in to \
                 sites the user signed in to there. The user can watch it live in the app. Use \
                 it for a site that needs a login or steps on the page; web_scrape is lighter \
                 for a public page."
            }
            Self::Read => {
                "Read the page open in your browser: its text, with every link, button and field \
                 marked like [ref=e12]. Use those refs with browser_click, browser_type and \
                 browser_select. Read again after the page changes. Give a CSS selector to read \
                 only that part of a long page."
            }
            Self::Click => "Click an element of the page by its ref from the last browser_read.",
            Self::Type => {
                "Put text in a field of the page by its ref from the last browser_read, \
                 replacing what it held; submit presses Return after it. Never type a password \
                 or a sign-in code."
            }
            Self::Select => {
                "Pick an option of a dropdown by its ref from the last browser_read and the \
                 option's text."
            }
            Self::Key => "Press a key on the page, such as Enter, Escape, Tab or Control+a.",
            Self::Scroll => "Scroll the page, to load or show more of it.",
            Self::SignIn => {
                "Have the user sign in to the site open in your browser: open its sign-in page \
                 first. They do it themselves in the app, codes included, while your other \
                 browser tools wait. The site stays signed in for later. Use it whenever a page \
                 asks for a login, a code or a check that you are human."
            }
        }
    }

    fn parameters(self) -> Value {
        let element = json!({
            "type": "string",
            "pattern": "^e[0-9]+$",
            "description": "The element's ref from browser_read, such as e12."
        });
        let (properties, required) = match self {
            Self::Open => (
                json!({ "url": { "type": "string", "description": "The full web address." } }),
                json!(["url"]),
            ),
            Self::Read => (
                json!({ "selector": { "type": "string", "description": "A CSS selector, such as \"main\"." } }),
                json!([]),
            ),
            Self::Click => (json!({ "element": element }), json!(["element"])),
            Self::Type => (
                json!({
                    "element": element,
                    "text": { "type": "string", "maxLength": MAX_TEXT_CHARS },
                    "submit": { "type": "boolean", "description": "Press Return after it." }
                }),
                json!(["element", "text"]),
            ),
            Self::Select => (
                json!({
                    "element": element,
                    "option": { "type": "string", "description": "The option's text." }
                }),
                json!(["element", "option"]),
            ),
            Self::Key => (
                json!({ "key": { "type": "string", "maxLength": MAX_KEY_CHARS } }),
                json!(["key"]),
            ),
            Self::Scroll => (
                json!({ "direction": { "type": "string", "enum": ["up", "down"] } }),
                json!(["direction"]),
            ),
            Self::SignIn => (
                json!({ "site": { "type": "string", "maxLength": MAX_SITE_CHARS, "description": "The site's name, such as GitHub." } }),
                json!(["site"]),
            ),
        };

        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false
        })
    }
}

/// How the turn may ask the user to sign in.
pub(crate) struct SignIn {
    pub(crate) app: Arc<App>,
    pub(crate) user: String,
    pub(crate) run_id: String,
    pub(crate) session_id: String,
}

/// Registers the browser tools, and returns what they read of the page: only opening and
/// reading unless the turn may `act`, and signing in when `sign_in` says how.
pub(crate) fn register(
    registry: &mut ToolRegistry,
    browser: &Arc<Browser>,
    act: bool,
    sign_in: Option<SignIn>,
) -> Arc<Reading> {
    use strum::IntoEnumIterator;

    let reading = Arc::new(Reading {
        browser: browser.clone(),
        last: Mutex::default(),
    });

    for kind in BrowserTool::iter() {
        if kind != BrowserTool::SignIn && (act || !kind.acts()) {
            registry.register(Arc::new(Step {
                kind,
                reading: reading.clone(),
            }));
        }
    }

    if let Some(asks) = sign_in.filter(|_| act) {
        registry.register(Arc::new(SignInTool {
            browser: browser.clone(),
            asks,
        }));
    }

    reading
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenArgs {
    url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadArgs {
    #[serde(default)]
    selector: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClickArgs {
    element: ElementRef,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TypeArgs {
    element: ElementRef,
    text: String,
    #[serde(default)]
    submit: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectArgs {
    element: ElementRef,
    option: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyArgs {
    key: String,
}

#[derive(Clone, Copy, Deserialize, strum::IntoStaticStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
enum Direction {
    Up,
    Down,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScrollArgs {
    direction: Direction,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignInArgs {
    site: String,
}

/// An element of the page, as `browser_read` marks it.
#[derive(Deserialize)]
#[serde(try_from = "String")]
struct ElementRef(String);

impl TryFrom<String> for ElementRef {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let plain = text.trim().trim_start_matches('@');
        let number = plain.strip_prefix('e').unwrap_or_default();

        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!(
                "\"{text}\" is not a ref: give one from browser_read, such as e12"
            ));
        }

        Ok(Self(format!("@{plain}")))
    }
}

fn args<T: DeserializeOwned>(args: &Value) -> Result<T, String> {
    serde_json::from_value(args.clone()).map_err(|e| format!("Bad arguments: {e}"))
}

/// The page in the turn's browser, and what the turn read of it.
pub(crate) struct Reading {
    browser: Arc<Browser>,
    /// The last read, until a step, which can change the page.
    last: Mutex<Option<Snapshot>>,
}

/// A page as one read got it.
struct Snapshot {
    selector: Option<String>,
    address: String,
    text: String,
}

impl Snapshot {
    /// What `text` says of the element `mark`, such as `[ref=e12]`, when it names just one so.
    fn element(&self, mark: &str) -> Option<&str> {
        let mut named = self.text.lines().filter(|line| line.contains(mark));
        let line = named.next().filter(|_| named.next().is_none())?;
        let words = line.trim_start().trim_start_matches("- ");
        (words.matches(mark).count() == 1).then_some(words)
    }
}

impl Reading {
    async fn snapshot(&self, selector: Option<String>) -> Result<Snapshot, String> {
        let command = match &selector {
            Some(selector) => json!(["snapshot", "--compact", "--selector", selector]),
            None => json!(["snapshot", "--compact"]),
        };
        let page = self.browser.command(command).await?;
        let text = |key: &str| page[key].as_str().unwrap_or_default().to_owned();
        Ok(Snapshot {
            selector,
            address: text("origin"),
            text: text("snapshot"),
        })
    }

    /// What the step `kind` with `given` acts on, for its card, or why the last read cannot
    /// say.
    pub(crate) async fn aim(&self, kind: BrowserTool, given: &Value) -> Result<Aim, String> {
        let again = "look again with browser_read";
        let element = match kind {
            BrowserTool::Click => Some(args::<ClickArgs>(given)?.element),
            BrowserTool::Type => Some(args::<TypeArgs>(given)?.element),
            BrowserTool::Select => Some(args::<SelectArgs>(given)?.element),
            _ => None,
        };
        let mark =
            element.map(|ElementRef(mark)| format!("[ref={}]", mark.trim_start_matches('@')));
        let (selector, address, words) = {
            let last = crate::lock(&self.last);
            let last = (last.as_ref())
                .ok_or_else(|| format!("the page was not read since the last step: {again}"))?;
            let words = match &mark {
                Some(mark) => Some(last.element(mark).map(str::to_owned).ok_or_else(|| {
                    format!("the last read does not name one such element: {again}")
                })?),
                None => None,
            };
            (last.selector.clone(), last.address.clone(), words)
        };

        // The page can have changed by itself.
        let now = self.snapshot(selector).await?;
        let same_element = mark
            .as_ref()
            .is_none_or(|mark| now.element(mark) == words.as_deref());

        if address.is_empty() || now.address != address || !same_element {
            return Err(format!("the page is not as you read it: {again}"));
        }

        let what = match words.zip(mark) {
            Some((words, mark)) => What::Element(words.replace(&mark, "").trim_end().to_owned()),
            None => What::Focus(self.browser.focus().await?),
        };
        let title = self.browser.command(json!(["get", "title"])).await?;
        Ok(Aim {
            what,
            line: String::new(),
            on: On::Page {
                title: title["title"].as_str().unwrap_or_default().to_owned(),
                address,
                tab: None,
            },
        })
    }
}

/// Every step but signing in.
struct Step {
    kind: BrowserTool,
    reading: Arc<Reading>,
}

impl Step {
    async fn run(&self, given: &Value) -> Result<String, String> {
        let browser = &self.reading.browser;

        if !matches!(self.kind, BrowserTool::Read) {
            *crate::lock(&self.reading.last) = None;
        }

        let command = match self.kind {
            BrowserTool::Open => {
                let url = web_address(&args::<OpenArgs>(given)?.url)?;
                browser.open(&url).await?;
                return self.read(None).await;
            }
            BrowserTool::Read => {
                return self.read(args::<ReadArgs>(given)?.selector).await;
            }
            BrowserTool::Click => json!(["click", args::<ClickArgs>(given)?.element.0]),
            BrowserTool::Type => {
                let TypeArgs {
                    element,
                    text,
                    submit,
                } = args(given)?;

                if text.chars().count() > MAX_TEXT_CHARS {
                    return Err(format!(
                        "Type at most {MAX_TEXT_CHARS} characters at a time."
                    ));
                }

                browser.command(json!(["fill", element.0, text])).await?;

                if !submit {
                    return Ok("Done.".to_owned());
                }

                json!(["press", "Enter"])
            }
            BrowserTool::Select => {
                let SelectArgs { element, option } = args(given)?;
                json!(["select", element.0, option])
            }
            BrowserTool::Key => {
                let KeyArgs { key } = args(given)?;

                if key.chars().count() > MAX_KEY_CHARS {
                    return Err("That is not a key. Use browser_type for text.".to_owned());
                }

                json!(["press", key])
            }
            BrowserTool::Scroll => {
                let direction: &str = args::<ScrollArgs>(given)?.direction.into();
                json!(["scroll", direction, "600"])
            }
            BrowserTool::SignIn => return Err("Use browser_sign_in.".to_owned()),
        };
        browser.command(command).await?;

        let now = browser.command(json!(["get", "url"])).await;
        Ok(
            match now.as_ref().ok().and_then(|now| now["url"].as_str()) {
                Some(url) => format!("Done. The page is {url}"),
                None => "Done.".to_owned(),
            },
        )
    }

    async fn read(&self, selector: Option<String>) -> Result<String, String> {
        let page = self.reading.snapshot(selector).await?;
        let (url, text) = (page.address.clone(), page.text.clone());
        *crate::lock(&self.reading.last) = Some(page);

        if text.trim().is_empty() {
            return Ok(format!(
                "{url}\n\nThe page shows nothing yet. Read it again."
            ));
        }

        Ok(match text.char_indices().nth(PAGE_CHARS) {
            None => format!("{url}\n\n{text}"),
            Some((end, _)) => format!(
                "{url}\n\n{}\n\n(The page goes on. Read a part of it with a selector.)",
                &text[..end]
            ),
        })
    }
}

#[async_trait]
impl Tool for Step {
    fn name(&self) -> &str {
        self.kind.into()
    }

    fn description(&self) -> &str {
        self.kind.describe()
    }

    fn parameters(&self) -> Value {
        self.kind.parameters()
    }

    // They share one page, so each waits for the one before it.
    fn concurrent(&self) -> bool {
        false
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(WAIT.as_secs() + 30)
    }

    /// Never says what is typed.
    fn humanize(&self, given: &Value) -> String {
        match self.kind {
            BrowserTool::Open => match given
                .get("url")
                .and_then(Value::as_str)
                .and_then(|url| web_address(url).ok())
                .and_then(|url| url::Url::parse(&url).ok())
                .and_then(|url| url.host_str().map(str::to_owned))
            {
                Some(host) => format!("Opening {host} in the browser"),
                None => "Opening a page in the browser".to_owned(),
            },
            BrowserTool::Read => "Reading the page in the browser".to_owned(),
            BrowserTool::Click => "Clicking in the browser".to_owned(),
            BrowserTool::Type => "Typing in the browser".to_owned(),
            BrowserTool::Select => "Choosing an option in the browser".to_owned(),
            BrowserTool::Key => "Pressing a key in the browser".to_owned(),
            BrowserTool::Scroll => "Scrolling in the browser".to_owned(),
            BrowserTool::SignIn => "Asking you to sign in".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let cancel = ctx.cancel_token().clone();
        let run = keep_alive(&ctx, "Using the browser", self.run(&ctx.args));

        Ok(match cancel.run_until_cancelled(run).await {
            Some(Ok(said)) => ToolResult::success(id, said),
            Some(Err(reason)) => ToolResult::failure(id, reason),
            None => ToolResult::failure(id, "The user stopped the turn."),
        })
    }
}

/// `browser_sign_in`: the user has the browser until they answer the card or
/// hand it back from the panel.
struct SignInTool {
    browser: Arc<Browser>,
    asks: SignIn,
}

#[async_trait]
impl Tool for SignInTool {
    fn name(&self) -> &str {
        BrowserTool::SignIn.into()
    }

    fn description(&self) -> &str {
        BrowserTool::SignIn.describe()
    }

    fn parameters(&self) -> Value {
        BrowserTool::SignIn.parameters()
    }

    fn concurrent(&self) -> bool {
        false
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(2 * WAIT.as_secs() + 30)
    }

    fn humanize(&self, given: &Value) -> String {
        match super::args::text(given, "site") {
            Some(site) => format!("Asking you to sign in to {site}"),
            None => "Asking you to sign in".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let site = match args::<SignInArgs>(&ctx.args) {
            Ok(SignInArgs { site }) => site.trim().to_owned(),
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        if site.is_empty() || site.chars().count() > MAX_SITE_CHARS {
            return Ok(ToolResult::failure(
                id,
                format!("Give the site's name in 1 to {MAX_SITE_CHARS} characters."),
            ));
        }

        let Some(_held) = self.browser.hold_open().await else {
            return Ok(ToolResult::failure(
                id,
                "No page is open. Open the site's sign-in page with browser_open first.",
            ));
        };
        let option = |label: &str| ChoiceOption {
            label: label.to_owned(),
            description: String::new(),
        };
        let ask = ChoiceAsk {
            question: format!("Sign in to {site} in Thingy's browser."),
            options: vec![option(DONE), option(NOT_NOW)],
            multi_select: false,
        };
        let asked = keep_alive(
            &ctx,
            "Waiting for the user to sign in",
            self.asks.app.ask_choice(
                &self.asks.user,
                &self.asks.run_id,
                &self.asks.session_id,
                ask,
                WAIT,
                ctx.cancel_token(),
            ),
        );
        let signed_in = "The user says they signed in. Read the page to go on.";

        let answered = tokio::select! {
            answered = asked => answered,
            () = self.browser.handed_back() => return Ok(ToolResult::success(id, signed_in)),
        };

        Ok(match answered {
            Ok(Chosen::Picked(labels)) if labels.iter().any(|label| label == DONE) => {
                ToolResult::success(id, signed_in)
            }
            Ok(Chosen::Picked(_)) => ToolResult::success(
                id,
                "The user does not want to sign in now. Do not ask again: go on without it or stop.",
            ),
            Ok(Chosen::Typed(text)) => {
                ToolResult::success(id, format!("The user answered: {text}"))
            }
            Err(NoAnswer::TimedOut) => ToolResult::failure(
                id,
                "The user did not sign in in time. Do not ask again now: say what you need and stop.",
            ),
            Err(NoAnswer::Cancelled) => ToolResult::failure(id, "The user stopped the turn."),
            Err(NoAnswer::Gone) => ToolResult::failure(id, "The turn is no longer running."),
        })
    }
}
