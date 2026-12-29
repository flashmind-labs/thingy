//! Tools that ask first in a run that another person's text can speak through, as
//! that text can make the assistant want what the user does not. In a chat that
//! somebody shared, and while a chat can repeat one that it read, each call that
//! keeps something for good, runs a command, acts on a device or a page, or opens
//! a web address shows the user a card. The cards of apps and added servers say there whose text
//! it is, and save no rule. In a run on what an outside event brought, the calls that keep
//! something or use the phone show a card. Everywhere else these tools are as ever.

use super::{
    SEND_IMAGE, bots,
    browser::{BrowserTool, Reading},
    cards::{self, products},
    connect::{app_triggers, keep_alive, mcp_servers, webhooks},
    dashboards,
    devices::{
        Devices,
        mac::{Mac, MacTool},
    },
    files::{Here, documents, file},
    habits, memory, sessions,
    shell::{self, command_secrets::Vault},
    skills::{self, install_skill},
};
use crate::{
    account::user::User,
    agent::{live::LiveRun, shared_chat::is_marked},
    apps::grants::REQUEST_GRANT,
    apps::permissions::{
        ASKS_FIRST, ApprovalPayload, Approved, Asker, CardAnswer, DENIED, SKIPPED, capitalize,
        lookup, shown_arguments,
    },
    invisible,
    protocol::{Approval, ApprovalField, Run, desktop::TabId},
    routines::{
        cron::{CHANGING_TOOLS, END_ROUTINE},
        listeners::{self, starts_for, tools as listener},
        waits::WAIT_FOR_USER,
    },
    store::{Outside, Store},
};
use anyhow::Result;
use async_trait::async_trait;
use flashmind::{
    core::CancellationToken,
    types::{
        ToolRegistry,
        tool::{Tool, ToolContext, ToolResult},
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::time::timeout;
use url::Url;
use uuid::Uuid;

/// Whose text can speak through a run, so its calls ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Speaks {
    /// The person who shared the chat.
    SharedChat,
    /// The person who shared a chat that this one read.
    ReadShared,
    /// Whoever wrote what an outside event brought, such as a mail.
    Event,
    /// The same, in what an earlier run on such an event left in the chat.
    SawEvent,
}

impl Speaks {
    /// Why the card asks.
    fn why(self) -> &'static str {
        match self {
            Self::SharedChat => "Someone shared this chat with you.",
            Self::ReadShared => "This chat read a chat that someone shared with you.",
            Self::Event => "An event from outside, such as an email, started this.",
            Self::SawEvent => {
                "This chat has what an event from outside, such as an email, started before."
            }
        }
    }

    /// Those whose text a run has, the one to name on a card first.
    pub(crate) fn of(
        shared_chat: bool,
        read_shared: bool,
        outside: Option<Outside>,
    ) -> impl Iterator<Item = Self> {
        [
            shared_chat.then_some(Self::SharedChat),
            read_shared.then_some(Self::ReadShared),
            outside.map(|outside| match outside {
                Outside::Event | Outside::Routine => Self::Event,
                Outside::Seen => Self::SawEvent,
            }),
        ]
        .into_iter()
        .flatten()
    }

    /// Whether calls to `tool` can ask then.
    pub(crate) fn asks_for(self, tool: &str) -> bool {
        TOOLS.contains(&tool)
            || CHANGING_TOOLS.contains(&tool)
            || PHONE.contains(&tool)
            || match self {
                Self::SharedChat | Self::ReadShared => {
                    ACTING.contains(&tool)
                        || STEPS.iter().any(|(_, name)| *name == tool)
                        || OPENING.contains(&tool)
                        || OPENING_FIRST.contains(&tool)
                        || lookup(tool).is_some()
                }
                // A run on an event has no commands, and those of later runs do not ask for it.
                Self::Event | Self::SawEvent => false,
            }
    }

    /// What `tool` with `args` would do that asks then.
    fn change(self, tool: &str, args: &Value) -> Option<Change> {
        let of_shared = || match self {
            Self::SharedChat | Self::ReadShared => act(tool, args)
                .or_else(|| step(tool))
                .or_else(|| opens(tool, args)),
            Self::Event | Self::SawEvent => None,
        };
        change(tool, args)
            .or_else(of_shared)
            .or_else(|| phone(tool))
    }

    /// What the action of its cards ends with. The apps know the cards by it too.
    fn from(self) -> &'static str {
        match self {
            Self::SharedChat | Self::ReadShared => " from a shared chat",
            Self::Event | Self::SawEvent => " from an outside event",
        }
    }
}

/// What says on `approval`, at the end of its action, whose text the run has; `None` when it is
/// not a card of [`Guard`].
pub(crate) fn ending(approval: &Approval) -> Option<&'static str> {
    [Speaks::SharedChat, Speaks::Event]
        .into_iter()
        .map(Speaks::from)
        .find(|from| approval.action.ends_with(from))
}

/// Whether `approval` is a card of a call that [`Guard`] stopped, or of an app's action that it
/// marked: a yes to it is for that call alone.
pub(crate) fn is_card(approval: &Approval) -> bool {
    ending(approval).is_some()
}

/// What a call would do, as its card says it.
struct Change {
    app: Cow<'static, str>,
    /// Such as "save a memory". The card adds where it comes from.
    action: &'static str,
}

/// What `tool` with `args` would run, write or do on a device or a page, which can
/// also send out what the run knows. `None` when it only reads.
fn act(tool: &str, args: &Value) -> Option<Change> {
    let given = |key: &str| args.get(key).is_some_and(|value| !value.is_null());
    let (app, action) = match tool {
        shell::NAME => ("Commands", "run a command"),
        sessions::SESSION => {
            let writes = args.get("action").and_then(Value::as_str) == Some("write");
            writes.then_some(("Commands", "type into a running command"))?
        }
        // A file saved on a device can be one that runs later.
        file::NAME if given("to") => ("Files", "save a file"),
        file::NAME => {
            let source = file::source(args);
            let fetches = matches!(source, Ok(file::Source::Here(Here::Url(_))));
            fetches.then_some(("Files", OPEN))?
        }
        "open_app" => given("uri").then_some(("Phone", "open a link on your phone"))?,
        _ => return None,
    };
    Some(Change {
        app: app.into(),
        action,
    })
}

/// The tools `act` knows.
const ACTING: &[&str] = &[shell::NAME, sessions::SESSION, file::NAME, "open_app"];

const OPEN: &str = "open a web address";

/// The tools that open, fetch or call a web address that the model names. The address itself
/// can carry what the run knows to whoever has the site. A search by words does not: its words
/// go only to the search service.
const OPENING: &[&str] = &[
    "web_scrape",
    "web_map",
    "web_crawl",
    "web_extract",
    SEND_IMAGE,
    products::NAME,
    cards::NAME,
    webhooks::VERIFY_PUBLIC_URL,
];

/// Those whose card waits while the run goes on: the next steps go by the page, and a skill
/// shows a card of its own once it is fetched.
const OPENING_FIRST: &[&str] = &["browser_open", "chrome_open", install_skill::NAME];

/// What `tool` with `args` opens. An app's tool gets here only when it is one of the readers
/// that [`Guard::wrap`] is told of.
fn opens(tool: &str, args: &Value) -> Option<Change> {
    let app = match tool {
        "browser_open" => "Browser".into(),
        "chrome_open" => "Chrome".into(),
        install_skill::NAME => "Skills".into(),
        webhooks::VERIFY_PUBLIC_URL => "Webhooks".into(),
        tool if OPENING.contains(&tool) => "Web".into(),
        tool => {
            let (app, _) = lookup(tool)?;
            may_name_address(args).then(|| app.name().into())?
        }
    };
    Some(Change { app, action: OPEN })
}

/// Calls `visit` with each text in `value`, at any depth, and whether its name says that it
/// is an address.
fn each_text(value: &Value, is_named: bool, visit: &mut impl FnMut(&str, bool)) {
    match value {
        Value::String(text) => visit(text.trim(), is_named),
        Value::Array(items) => items
            .iter()
            .for_each(|item| each_text(item, is_named, visit)),
        Value::Object(map) => map.iter().for_each(|(key, value)| {
            let key = key.to_ascii_lowercase();
            let names = [
                "url", "uri", "link", "href", "domain", "host", "hostname", "site", "address",
                "endpoint",
            ];
            let forms = [
                Some(key.as_str()),
                key.strip_suffix('s'),
                key.strip_suffix("es"),
            ];
            let is_named = names
                .iter()
                .any(|name| forms.iter().flatten().any(|form| form.ends_with(name)));
            each_text(value, is_named, visit);
        }),
        _ => {}
    }
}

/// Whether `args` of a tool that we do not know can name an address. A host alone in a longer
/// text looks like any other word, so it does not count.
fn may_name_address(args: &Value) -> bool {
    let mut may = false;
    each_text(args, false, &mut |text, is_named| {
        may |= text.contains("://") || is_named && !text.is_empty();
    });
    may
}

/// The web addresses that `args` name, each once, as a browser reads them: a host in other
/// letters than it seems shows as it is. With `in_text`, also those inside a longer text.
fn addresses(args: &Value, in_text: bool) -> Vec<String> {
    let web = |text: &str| {
        let url = Url::parse(text).ok()?;
        let is_web = matches!(url.scheme(), "http" | "https") && url.has_host();
        is_web.then(|| url.to_string())
    };
    let mut found = Vec::new();
    each_text(args, false, &mut |text, is_named| {
        // The tools take one with no scheme too.
        let bare = || is_named.then(|| web(&format!("https://{text}")))?;
        let whole = web(text).or_else(bare);
        let words = text.split(|c: char| c.is_whitespace() || "<>()[]{}\"'`".contains(c));
        let inside = words.filter_map(|word| web(&word[word.find("http")?..]));

        match whole {
            Some(address) => found.push(address),
            None if in_text => found.extend(inside),
            None => {}
        }
    });
    let mut seen = HashSet::new();
    found.retain(|address| seen.insert(address.clone()));
    found
}

/// The tools that press, type and choose on the user's Mac, in their Chrome and in
/// the server's browser. Each step goes by what the last look showed, so its card
/// waits while the run goes on. Looking and scrolling do not ask.
const STEPS: &[(&str, &str)] = &[
    ("Mac", "mac_click"),
    ("Mac", "mac_type"),
    ("Mac", "mac_key"),
    ("Mac", "mac_open"),
    ("Chrome", "chrome_click"),
    ("Chrome", "chrome_type"),
    ("Browser", "browser_click"),
    ("Browser", "browser_type"),
    ("Browser", "browser_select"),
    ("Browser", "browser_key"),
];

/// The app of `tool` when it is one of [`STEPS`].
fn step(tool: &str) -> Option<Change> {
    let (app, _) = STEPS.iter().find(|(_, name)| *name == tool)?;
    Some(Change {
        app: (*app).into(),
        action: "take a step",
    })
}

/// The tools that act on the user's phone, which text from outside does not use by itself.
const PHONE: &[&str] = &["set_alarm", "open_app", "open_maps"];

fn phone(tool: &str) -> Option<Change> {
    let action = match tool {
        "set_alarm" => "set an alarm",
        "open_app" => "open an app on your phone",
        "open_maps" => "open a map on your phone",
        _ => return None,
    };
    Some(Change {
        app: "Phone".into(),
        action,
    })
}

/// What `tool` with `args` would change for good; `None` when it changes nothing,
/// or asks by itself.
fn change(tool: &str, args: &Value) -> Option<Change> {
    let (app, action) = match tool {
        memory::NAME => ("Memories", memory::change(args)?),
        skills::NAME => ("Skills", skills::change(args)?),
        habits::NAME => ("Habits", habits::change(args)?),
        "event_topics" => {
            let changes = args.get("changes").and_then(Value::as_array)?;
            (!changes.is_empty()).then_some(("Routines", "change what wakes Thingy"))?
        }
        "cron_edit" => ("Routines", "change a routine"),
        "cron_delete" => ("Routines", "delete a routine"),
        "routine_check" => ("Routines", "change what a routine reads first"),
        END_ROUTINE => ("Routines", "end a routine"),
        "routine_context" => ("Routines", "change what a routine starts with"),
        "wake_me" => ("Routines", "wait for work to end"),
        tool if CHANGING_TOOLS.contains(&tool) => ("Routines", "add a routine"),
        "place_save" => ("Places", "save a place"),
        "place_delete" => ("Places", "delete a place"),
        documents::INDEX => ("Documents", "keep a document"),
        documents::FORGET => ("Documents", "delete a document"),
        bots::CREATE => ("Bots", "add a bot"),
        bots::UPDATE => ("Bots", "change a bot"),
        bots::DELETE => ("Bots", "delete a bot"),
        dashboards::SAVE_NAME => ("Dashboards", "save a dashboard"),
        dashboards::DELETE_NAME => ("Dashboards", "delete a dashboard"),
        WAIT_FOR_USER => ("Routines", "leave work for a later run"),
        mcp_servers::SET_ICON => (mcp_servers::APP_NAME, "change an MCP server's icon"),
        _ => return None,
    };
    Some(Change {
        app: app.into(),
        action,
    })
}

/// The tools `change` knows, whatever they are called with.
const TOOLS: &[&str] = &[
    memory::NAME,
    skills::NAME,
    habits::NAME,
    "event_topics",
    "place_save",
    "place_delete",
    documents::INDEX,
    documents::FORGET,
    bots::CREATE,
    bots::UPDATE,
    bots::DELETE,
    dashboards::SAVE_NAME,
    dashboards::DELETE_NAME,
    END_ROUTINE,
    WAIT_FOR_USER,
    mcp_servers::SET_ICON,
];

/// The tools that ask by themselves in every chat, on cards of their own. Those of listeners
/// keep something and open an address.
const ASKING: &[&str] = &[
    webhooks::CREATE,
    webhooks::UPDATE,
    webhooks::DELETE,
    webhooks::SET_PUBLIC_URL,
    app_triggers::CREATE,
    app_triggers::DELETE,
    mcp_servers::ADD,
    mcp_servers::DEPLOY,
    mcp_servers::REMOVE,
    mcp_servers::SET_PROXY,
    mcp_servers::SET_COMPUTER,
    install_skill::NAME,
    REQUEST_GRANT,
    listener::PREVIEW,
    listener::CREATE,
    listener::UPDATE,
    listener::DELETE,
];

/// The tools that read other chats, and so can bring in what another person
/// shared. Scripts call them too.
const READERS: &[&str] = &["chat_read", "chat_search"];

/// Where a run's steps look.
#[derive(Default)]
pub(crate) struct Sights {
    pub(crate) mac: Option<Arc<Mac>>,
    pub(crate) browser: Option<Arc<Reading>>,
}

impl Sights {
    /// What the step `tool` with `args` acts on, or why that is not known, which the assistant
    /// can change with a new look. `None` when `args` say it.
    async fn aim(&self, tool: &str, args: &Value) -> Result<Option<Aim>, String> {
        // It goes to its address, whatever is there now.
        if OPENING_FIRST.contains(&tool) {
            return Ok(None);
        }

        if let (Some(mac), Ok(kind)) = (&self.mac, tool.parse::<MacTool>()) {
            return mac.aim(kind, args).await;
        }

        if let (Some(reading), Ok(kind)) = (&self.browser, tool.parse::<BrowserTool>()) {
            return reading.aim(kind, args).await.map(Some);
        }

        Ok(None)
    }
}

/// What a step acts on, as the last look had it.
pub(crate) struct Aim {
    pub(crate) what: What,
    /// All that the look has of it, which tells it from others by the same name.
    pub(crate) line: String,
    pub(crate) on: On,
}

/// What a step presses or types into, such as `button "Save"`.
#[derive(PartialEq, Eq)]
pub(crate) enum What {
    Element(String),
    /// Whatever has the focus; `None` when that is not known.
    Focus(Option<String>),
}

pub(crate) enum On {
    /// A window on the Mac, by its app and title.
    Window(String),
    Page {
        title: String,
        address: String,
        /// Its tab, where there are more.
        tab: Option<TabId>,
    },
}

/// The most of a name that a page gives itself on a card.
const NAME_CHARS: usize = 300;

impl Aim {
    /// Whether `other` is the same element in the same place. A page's title can count what is
    /// new on it, so it does not matter.
    pub(crate) fn is(&self, other: &Self) -> bool {
        let same_place = match (&self.on, &other.on) {
            (On::Window(one), On::Window(other)) => one == other,
            (On::Page { address: one, .. }, On::Page { address: other, .. }) => one == other,
            _ => false,
        };
        same_place && self.what == other.what && self.line == other.line
    }

    /// The card's fields for it. A page and an app choose their names, so the labels say whose
    /// words those are.
    fn fields(&self) -> Vec<ApprovalField> {
        let named = |label: &str, name: &str| {
            let name = match name.trim() {
                "" => "(no name)".to_owned(),
                name => invisible::start(name, NAME_CHARS),
            };
            field(label, name)
        };
        let what = |by: &str| match &self.what {
            What::Element(element) => named(&format!("Element, as the {by} names it"), element),
            What::Focus(Some(element)) => {
                named(&format!("Has the focus, as the {by} names it"), element)
            }
            What::Focus(None) => field(
                &format!("Has the focus, as the {by} names it"),
                "(not known)".to_owned(),
            ),
        };

        match &self.on {
            On::Window(window) => {
                vec![what("app"), named("Window, as the app names it", window)]
            }
            On::Page { title, address, .. } => vec![
                what("page"),
                named("Page, as it names itself", title),
                field("Address", invisible::shown(address)),
            ],
        }
    }
}

/// Makes the calls of a run ask, and those of its agents.
pub(crate) struct Guard {
    pub(crate) store: Store,
    pub(crate) user: Arc<User>,
    pub(crate) run: Run,
    /// Told when the run reads a shared chat.
    pub(crate) live: Option<Arc<LiveRun>>,
    /// The calls the user just allowed.
    pub(crate) approved: Approved,
    /// Where commands and files go, and the chat's command sessions, for the cards.
    pub(crate) devices: Arc<Devices>,
    pub(crate) sessions: Option<sessions::Place>,
    /// The user's secrets, which no card shows.
    pub(crate) vault: Arc<Vault>,
    /// What the run read of the pages and the screen that its steps act on.
    pub(crate) sights: Sights,
    /// The routine that the run is of.
    pub(crate) routine: Option<Uuid>,
    /// Another person shared the run's chat.
    pub(crate) shared_chat: bool,
    /// What text from outside has to do with the run.
    pub(crate) outside: Option<Outside>,
    /// A tool gave the run text from a shared chat.
    pub(crate) read: AtomicBool,
}

impl Guard {
    /// Puts the tools of `registry` that this is about behind the guard. No rule the
    /// user saved covers these calls: each asks. `readers` are the tools of apps that can
    /// open an address with no card of their own. `steps` waits for the answers on them, on
    /// [`STEPS`] and on [`OPENING_FIRST`].
    pub(crate) fn wrap(
        self: &Arc<Self>,
        registry: &mut ToolRegistry,
        readers: &[String],
        steps: Option<Arc<dyn Asker>>,
    ) {
        // Its yes would count as one to the skill's own card.
        if steps.is_none() {
            registry.remove(install_skill::NAME);
        }

        let mut put = |name: &str, does: Does| {
            if let Some(tool) = registry.get(name).cloned() {
                registry.register(Arc::new(self.watched(tool, does)));
            }
        };

        // A shared chat is one for good.
        if !self.shared_chat {
            READERS.iter().for_each(|name| put(name, Does::Reads));
        }

        for name in ASKING {
            put(name, Does::Asks);
        }

        let phone = PHONE.iter().filter(|name| !ACTING.contains(name));

        for name in TOOLS
            .iter()
            .chain(CHANGING_TOOLS)
            .chain(ACTING)
            .chain(OPENING)
            .chain(phone)
        {
            put(name, Does::Changes(Answer::Resumes));
        }

        let steps_and_pages = STEPS.iter().map(|(_, name)| *name);
        let readers = readers.iter().map(String::as_str);

        // Without anyone to wait for, the run has no steps.
        for name in steps_and_pages
            .chain(OPENING_FIRST.iter().copied())
            .chain(readers)
        {
            put(
                name,
                Does::Changes(steps.clone().map_or(Answer::Resumes, Answer::Waits)),
            );
        }
    }

    /// `tools` of an agent of the run, with those that open an address behind the guard, its
    /// `readers` too. `asker` waits on their cards.
    pub(crate) fn for_agent_tools(
        self: &Arc<Self>,
        tools: Vec<Arc<dyn Tool>>,
        readers: &[String],
        asker: &Arc<dyn Asker>,
    ) -> Vec<Arc<dyn Tool>> {
        let opens = |name: &str| OPENING.contains(&name) || readers.iter().any(|own| own == name);
        let guarded = tools.into_iter().map(|tool| match opens(tool.name()) {
            true => self.for_agent(tool, asker.clone(), Approved::default()),
            false => tool,
        });
        guarded.collect()
    }

    /// `tool` of an agent of the run, whose card `asker` waits on. The tool takes the calls
    /// of `approved` as allowed.
    pub(crate) fn for_agent(
        self: &Arc<Self>,
        tool: Arc<dyn Tool>,
        asker: Arc<dyn Asker>,
        approved: Approved,
    ) -> Arc<dyn Tool> {
        Arc::new(self.watched(tool, Does::Changes(Answer::WaitsFor(asker, approved))))
    }

    fn watched(self: &Arc<Self>, tool: Arc<dyn Tool>, does: Does) -> Watched {
        // A run that did not begin so offers its tools as ever, also where it goes on.
        let asks = matches!(does, Does::Changes(_))
            && Speaks::of(self.shared_chat, false, self.outside)
                .any(|speaks| speaks.asks_for(tool.name()));
        Watched {
            description: asks.then(|| {
                format!(
                    "{} A call that changes something or opens a web address: {ASKS_FIRST}",
                    tool.description()
                )
            }),
            tool,
            does,
            guard: self.clone(),
        }
    }

    /// Whose text makes a call to `tool` with `args` ask, and what the call does; `None` when it
    /// runs without a card.
    fn asks(&self, tool: &str, args: &Value) -> Option<(Speaks, Change)> {
        let read = self.read.load(Ordering::Relaxed);
        Speaks::of(self.shared_chat, read, self.outside)
            .find_map(|speaks| Some((speaks, speaks.change(tool, args)?)))
    }

    /// `result` of call `id` to `tool` with `args`, whose card, if it stopped on one, says whose
    /// text the run has and hides nothing.
    async fn explained(
        &self,
        result: ToolResult,
        tool: &dyn Tool,
        id: &str,
        args: &Value,
    ) -> Result<ToolResult> {
        let read = self.read.load(Ordering::Relaxed);
        let speaks = Speaks::of(self.shared_chat, read, self.outside).next();
        let card = result
            .payload()
            .and_then(|payload| payload.as_any().downcast_ref::<ApprovalPayload>());
        let (Some(speaks), Some(ApprovalPayload { approval })) = (speaks, card) else {
            return Ok(result);
        };

        let mut fields = vec![field(WHY, speaks.why().to_owned())];
        fields.extend(approval.fields.iter().map(|field| ApprovalField {
            label: invisible::shown(&field.label),
            value: invisible::shown(&field.value),
            ..field.clone()
        }));

        if let Some(now) = self.now(tool.name(), args).await? {
            fields.push(field("Now", invisible::shown(&now)));
        }

        fields.extend(stream(tool, args));
        let approval = Approval {
            app: approval.app.clone(),
            action: format!("{}{}", approval.action, speaks.from()),
            fields,
            arguments: shown_arguments(&shown_value(args)),
        };
        Ok(ToolResult::interrupt(
            id,
            Arc::new(ApprovalPayload { approval }),
        ))
    }

    /// `approval`, the card of the action `tool` of an app or an added server with `args`. Where
    /// the text of a shared chat can speak it says so, has each argument in full after
    /// `warning`, and a yes is for that one call.
    pub(crate) fn app_card(
        &self,
        approval: Approval,
        warning: Option<ApprovalField>,
        tool: &dyn Tool,
        args: &Value,
    ) -> Approval {
        let read = self.read.load(Ordering::Relaxed);
        let Some(speaks) = Speaks::of(self.shared_chat, read, None).next() else {
            return approval;
        };

        let mut fields = vec![field(WHY, speaks.why().to_owned())];
        fields.extend(warning);
        fields.extend(arguments(&tool.parameters(), args));
        Approval {
            action: format!("{}{}", approval.action, speaks.from()),
            fields,
            arguments: shown_arguments(&shown_value(args)),
            ..approval
        }
    }

    /// The card of a call to `tool`, which does `change`.
    async fn card(
        &self,
        tool: &dyn Tool,
        args: &Value,
        (speaks, change): (Speaks, Change),
        aim: Option<&Aim>,
    ) -> Result<Approval> {
        let mut fields = vec![field(WHY, speaks.why().to_owned())];
        fields.extend(self.place(tool, args).await);
        fields.extend(aim.into_iter().flat_map(Aim::fields));

        if let Some(now) = self.now(tool.name(), args).await? {
            fields.push(field("Now", invisible::shown(&now)));
        }

        fields.extend(notes(tool.name(), args));

        if change.action == OPEN {
            let is_an_apps = lookup(tool.name()).is_some();
            let opened = addresses(args, is_an_apps).into_iter();
            fields.extend(opened.map(|address| field("Address", invisible::shown(&address))));
        }

        fields.extend(arguments(&tool.parameters(), args));

        Ok(Approval {
            app: change.app.into_owned(),
            action: format!("{}{}", change.action, speaks.from()),
            fields,
            arguments: shown_arguments(&shown_value(args)),
        })
    }

    /// Where a call to `tool` runs, as its arguments do not say it plainly.
    async fn place(&self, tool: &dyn Tool, args: &Value) -> Vec<ApprovalField> {
        if let Some(device) = self.device(tool.name(), args) {
            return vec![field(WHERE, device)];
        }

        match tool.name() {
            sessions::SESSION => self.session(args).await.unwrap_or_default(),
            name if step(name).is_some() => {
                vec![field("Step", invisible::shown(&tool.humanize(args)))]
            }
            _ => Vec::new(),
        }
    }

    /// The device that `tool` with `args` runs a command or saves a file on.
    fn device(&self, tool: &str, args: &Value) -> Option<String> {
        let device = match tool {
            shell::NAME => args.get("device").and_then(Value::as_str),
            file::NAME => file::to(args)?.device,
            _ => return None,
        };
        let device = device.filter(|name| !name.trim().is_empty());
        Some(invisible::shown(&capitalize(&self.devices.place(device))))
    }

    /// The command that an input goes to, and what it printed last. It stays open while the
    /// card waits.
    async fn session(&self, args: &Value) -> Option<Vec<ApprovalField>> {
        let place = self.sessions.as_ref()?;
        let session = args.get("session").and_then(Value::as_str)?.parse().ok()?;
        let running = place.running(session)?;
        let output = place.last_output(session).await.unwrap_or_default();
        place.keep_open(session);

        let output = match output.trim().is_empty() {
            true => "(nothing)".to_owned(),
            false => invisible::end(&self.vault.hide(&output), OUTPUT_CHARS),
        };
        Some(vec![
            field("Into", invisible::shown(&running)),
            field("Last output", output),
        ])
    }

    async fn now(&self, tool: &str, args: &Value) -> Result<Option<String>> {
        let ends = json!({ "id": self.routine });

        match tool {
            END_ROUTINE => now(&self.store, &self.user, "cron_delete", &ends).await,
            _ => now(&self.store, &self.user, tool, args).await,
        }
    }
}

/// The label of what every card of a guard says first.
pub(crate) const WHY: &str = "Why";

/// The label of the device on a card.
pub(crate) const WHERE: &str = "Where";

const OTHER_DEVICE: &str = "Not done: the user allowed this on another device than the one that \
     is linked now. Make the call again, so they can allow it there.";

/// The most of a command's last output that a card shows.
const OUTPUT_CHARS: usize = 2_000;

/// Leaves only reading of what `registry` keeps for good, and nothing on the phone, for a run
/// that an outside event started and that no routine of the user is behind.
pub(crate) fn only_reads(registry: &mut ToolRegistry, user: &Arc<User>) {
    if registry.contains(memory::NAME) {
        registry.register(memory::recall_tool(user));
    }

    for name in TOOLS.iter().chain(CHANGING_TOOLS).chain(PHONE) {
        match *name {
            memory::NAME => {}
            // These read too.
            skills::NAME | habits::NAME | "event_topics" => {
                if let Some(tool) = registry.get(name).cloned() {
                    registry.register(Arc::new(ReadsOnly { tool }));
                }
            }
            name => {
                registry.remove(name);
            }
        }
    }
}

/// Shows `approval` for call `id`, which counts for that call alone, and waits on `asker`
/// for the answer; what the model reads when it is no.
pub(crate) async fn ask(
    asker: &dyn Asker,
    id: &str,
    approval: Approval,
    cancel: &CancellationToken,
) -> Result<(), &'static str> {
    let Some(_asking) = asker.turn_to_ask(cancel).await else {
        return Err(DENIED);
    };

    match asker.answer(id, approval, cancel).await {
        CardAnswer::Allowed { .. } => Ok(()),
        CardAnswer::Denied => Err(DENIED),
        CardAnswer::Skipped => Err(SKIPPED),
    }
}

/// A tool of a run, as [`Guard`] puts it in the registry.
struct Watched {
    tool: Arc<dyn Tool>,
    does: Does,
    /// In place of the tool's own.
    description: Option<String>,
    guard: Arc<Guard>,
}

enum Does {
    Reads,
    /// It shows a card of its own, which has to say whose text the run has.
    Asks,
    Changes(Answer),
}

/// How a call gets the answer on its card.
enum Answer {
    /// The run ends on the card, and the answer starts one that goes on.
    Resumes,
    /// The call waits. The tool may show a card of its own after it.
    Waits(Arc<dyn Asker>),
    /// The call waits, and the tool takes the yes as one to its own card.
    WaitsFor(Arc<dyn Asker>, Approved),
}

impl Watched {
    /// Runs the tool within its own time, which a card that waits does not use up.
    async fn run(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let limit = match self.timeout_secs() {
            Some(_) => None,
            None => self.tool.timeout_secs(),
        };
        let Some(secs) = limit else {
            return self.tool.execute(ctx).await;
        };
        let id = ctx.tool_call_id;
        let run = timeout(Duration::from_secs(secs), self.tool.execute(ctx)).await;

        run.unwrap_or_else(|_| {
            let name = self.name();
            Ok(ToolResult::failure(
                id,
                format!("Tool '{name}' timed out after {secs}s"),
            ))
        })
    }
}

#[async_trait]
impl Tool for Watched {
    fn name(&self) -> &str {
        self.tool.name()
    }

    fn description(&self) -> &str {
        match &self.description {
            Some(description) => description,
            None => self.tool.description(),
        }
    }

    fn parameters(&self) -> Value {
        self.tool.parameters()
    }

    async fn execute(&self, mut ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        let guard = &self.guard;

        match &self.does {
            Does::Reads => {
                let result = self.tool.execute(ctx).await?;

                // Saved before the model gets the text, so however the run ends, what
                // carries it on knows.
                if is_marked(&result.output()) && !guard.read.load(Ordering::Relaxed) {
                    guard.store.note_read_shared(&guard.run).await?;
                    guard.read.store(true, Ordering::Relaxed);

                    if let Some(live) = &guard.live {
                        live.tell_read_shared();
                    }
                }

                Ok(result)
            }
            Does::Asks => {
                let args = ctx.args.clone();
                let result = self.tool.execute(ctx).await?;
                guard.explained(result, self.tool.as_ref(), id, &args).await
            }
            Does::Changes(answer) => {
                let name = self.tool.name();
                let Some(asks) = guard.asks(name, &ctx.args) else {
                    return self.run(ctx).await;
                };
                let asker = match answer {
                    Answer::Resumes => {
                        // Held until the call ended.
                        if let Some(allowed) = guard.approved.pass_on(name, id, &ctx.args) {
                            // The user's Mac can be another one than when the card showed.
                            if let Some(on) = allowed.device()
                                && guard.device(name, &ctx.args).is_some_and(|now| now != on)
                            {
                                return Ok(ToolResult::failure(id, OTHER_DEVICE));
                            }

                            return self.run(ctx).await;
                        }

                        let approval =
                            (guard.card(self.tool.as_ref(), &ctx.args, asks, None)).await?;
                        return Ok(ToolResult::interrupt(
                            id,
                            Arc::new(ApprovalPayload { approval }),
                        ));
                    }
                    // A yes that the run goes on from is to the tool's own card, and does no
                    // step by itself.
                    Answer::Waits(_) if guard.approved.holds(name, id, &ctx.args) => {
                        return self.run(ctx).await;
                    }
                    Answer::Waits(asker) | Answer::WaitsFor(asker, _) => asker.clone(),
                };
                let refused =
                    |why: String| Ok(ToolResult::failure(id, format!("Not done: {why}.")));
                let looking = guard.sights.aim(name, &ctx.args);
                let aim = match keep_alive(&ctx, "Looking at the page", looking).await {
                    Ok(aim) => aim,
                    Err(why) => return refused(why),
                };
                let approval =
                    (guard.card(self.tool.as_ref(), &ctx.args, asks, aim.as_ref())).await?;
                let asked = ask(asker.as_ref(), id, approval, ctx.cancel_token());

                if let Err(why) = keep_alive(&ctx, "Waiting for the user", asked).await {
                    return Ok(ToolResult::success(id, why));
                }

                let on_mac = aim.is_some() && name.parse::<MacTool>().is_ok();

                // What was there can have changed while the card waited.
                if let Some(aim) = aim {
                    let looking = guard.sights.aim(name, &ctx.args);

                    match keep_alive(&ctx, "Looking at the page", looking).await {
                        Ok(Some(now)) if now.is(&aim) => {}
                        Ok(_) => {
                            return refused(
                                "the page changed while the user answered: look again, then do \
                                 the step"
                                    .to_owned(),
                            );
                        }
                        Err(why) => return refused(why),
                    }

                    // The tab on the card, also when another is in front by now.
                    if let On::Page { tab: Some(tab), .. } = aim.on {
                        ctx.args["tab"] = json!(tab.0);
                    }
                }

                let _allowed = match answer {
                    Answer::WaitsFor(_, approved) => Some(approved.runs(name, id, &ctx.args)),
                    _ => None,
                };
                let Some(mac) = guard.sights.mac.as_ref().filter(|_| on_mac) else {
                    return self.run(ctx).await;
                };

                // A step that waits until the user gives back their Mac would go where they left
                // it. Without its request the Mac drops it.
                let mut holdings = mac.session.holdings();
                holdings.mark_unchanged();

                tokio::select! {
                    biased;
                    result = self.run(ctx) => result,
                    Ok(()) = holdings.changed() => refused(
                        "the user uses their Mac now, so the step was dropped: look again once \
                         they are done"
                            .to_owned(),
                    ),
                }
            }
        }
    }

    /// None when a card can wait inside the call: [`Self::run`] then times the tool alone.
    fn timeout_secs(&self) -> Option<u64> {
        match &self.does {
            Does::Changes(Answer::Waits(_) | Answer::WaitsFor(..)) => None,
            Does::Reads | Does::Asks | Does::Changes(Answer::Resumes) => self.tool.timeout_secs(),
        }
    }

    fn max_output_bytes(&self) -> usize {
        self.tool.max_output_bytes()
    }

    fn max_output_lines(&self) -> usize {
        self.tool.max_output_lines()
    }

    fn concurrent(&self) -> bool {
        self.tool.concurrent()
    }

    fn deferred(&self) -> bool {
        self.tool.deferred()
    }

    fn supports_background(&self) -> bool {
        self.tool.supports_background()
    }

    fn humanize(&self, args: &Value) -> String {
        self.tool.humanize(args)
    }
}

/// A tool that reads and changes, in a run that may only read.
struct ReadsOnly {
    tool: Arc<dyn Tool>,
}

#[async_trait]
impl Tool for ReadsOnly {
    fn name(&self) -> &str {
        self.tool.name()
    }

    fn description(&self) -> &str {
        self.tool.description()
    }

    fn parameters(&self) -> Value {
        self.tool.parameters()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        match change(self.name(), &ctx.args) {
            Some(_) => Ok(ToolResult::failure(
                ctx.tool_call_id,
                "Not done: an outside event started this turn, so it only reads. Tell the user \
                 what you would change, and they can ask for it.",
            )),
            None => self.tool.execute(ctx).await,
        }
    }

    fn concurrent(&self) -> bool {
        self.tool.concurrent()
    }

    fn humanize(&self, args: &Value) -> String {
        self.tool.humanize(args)
    }
}

/// `value` with what does not show in its texts written out.
fn shown_value(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(invisible::shown(text)),
        Value::Array(items) => Value::Array(items.iter().map(shown_value).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (invisible::shown(key), shown_value(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The card's fields for the arguments of a call, each in full. The user can only allow what
/// they can see, so what does not show is written out. One that the tool's `parameters` do not
/// have is named as such: it could pass for a field of the card's own.
fn arguments(parameters: &Value, args: &Value) -> Vec<ApprovalField> {
    let mut fields = Vec::new();

    for (key, value) in args.as_object().into_iter().flatten() {
        let known = parameters["properties"].get(key);
        // What the call does is the card's title.
        let is_title = key == "action" && known.is_some_and(|known| known.get("enum").is_some());

        if is_title || value.is_null() {
            continue;
        }

        // Before a list becomes JSON, which writes a line break as text.
        let text = match shown_value(value) {
            Value::String(text) => text,
            value => value.to_string(),
        };
        let label = match known {
            Some(_) => capitalize(&key.replace('_', " ")),
            None => format!(
                "Argument \"{}\", which this tool does not know",
                invisible::shown(key)
            ),
        };
        fields.push(field(&label, text));
    }

    fields
}

/// The stream that a listener tool opens or keeps open, in full. Its own card names the hosts and
/// leaves out the rest, which can carry what the run knows to whoever has the host.
fn stream(tool: &dyn Tool, args: &Value) -> Vec<ApprovalField> {
    if ![listener::PREVIEW, listener::CREATE, listener::UPDATE].contains(&tool.name()) {
        return Vec::new();
    }

    let source = listeners::Source::deserialize(&args["source"]);
    let addresses = source.map(|source| source.addresses()).unwrap_or_default();
    let mut fields: Vec<ApprovalField> = addresses
        .iter()
        .map(|address| field("Address", invisible::shown(address)))
        .collect();
    // The card has the rest of the arguments in words.
    let whole = json!({ "source": args["source"], "rules": args["rules"] });
    fields.extend(arguments(&tool.parameters(), &whole));
    fields
}

/// What the arguments of a call to `tool` do not say by themselves.
fn notes(tool: &str, args: &Value) -> Vec<ApprovalField> {
    let mut notes = Vec::new();
    let hides_content = match tool {
        documents::INDEX => args.get("source").is_some_and(|source| !source.is_null()),
        file::NAME => file::source(args).is_ok_and(|source| !source.is_written_out()),
        _ => false,
    };

    if hides_content {
        let note = "What the file holds is not shown here.";
        notes.push(field("Content", note.to_owned()));
    }

    let about_answer = match tool {
        sessions::SESSION => Some("The command stays open until you answer this."),
        tool if PHONE.contains(&tool) => {
            Some("Answer this on your phone: elsewhere it cannot be done.")
        }
        _ => None,
    };
    notes.extend(about_answer.map(|note| field("Note", note.to_owned())));

    if tool == file::NAME && file::to(args).is_some_and(|to| to.overwrite) {
        let note = "The file that is there, if there is one.";
        notes.push(field("Replaces", note.to_owned()));
    }

    notes
}

fn field(label: &str, value: String) -> ApprovalField {
    ApprovalField {
        label: label.to_owned(),
        value,
        item: None,
        email: None,
    }
}

/// What the call changes, replaces or deletes, as it is now, found as the tool
/// finds it. `None` for a call that only adds.
async fn now(store: &Store, user: &User, tool: &str, args: &Value) -> Result<Option<String>> {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    let given = |key: &str| text(key).unwrap_or_default();
    let action = given("action");

    let found = match tool {
        memory::NAME if action != "store" => {
            let rows = user.memories_by_ids(&[given("id").to_owned()]).await?;
            rows.into_iter().next().map(|row| row.content)
        }
        skills::NAME if action == "update" => {
            let name = given("name").trim();
            let mut skills = store.visible_skills(&user.skill_owner()).await?.into_iter();
            skills
                .find(|skill| skill.name.eq_ignore_ascii_case(name))
                .map(|skill| format!("{}: {}\n\n{}", skill.name, skill.description, skill.body))
        }
        "cron_edit" | "cron_delete" | "routine_check" | "routine_context" => {
            let id = match tool {
                "routine_check" | "routine_context" => given("routine"),
                _ => given("id"),
            };
            let id = id.parse::<Uuid>().ok();
            let mut routines = user.list_crons().await?.into_iter();
            routines
                .find(|routine| id.is_some() && routine.id.parse().ok() == id)
                .map(|routine| {
                    format!(
                        "{} ({}): {}",
                        routine.label, routine.schedule, routine.prompt
                    )
                })
        }
        "place_save" | "place_delete" => {
            let place = user.place_named(given("name").trim()).await?;

            // A new name replaces nothing.
            if place.is_none() && tool == "place_save" {
                return Ok(None);
            }

            place.map(|place| {
                format!(
                    "{}: {} ({}, {}), {} m, {} routines start there",
                    place.name,
                    place.address.unwrap_or_default(),
                    place.latitude,
                    place.longitude,
                    place.radius,
                    place.routines
                )
            })
        }
        documents::FORGET => {
            let mut documents = user.documents().await?.into_iter();
            documents
                .find(|row| row.id == given("document_id"))
                .map(|row| row.name)
        }
        bots::UPDATE | bots::DELETE => user
            .find_bot(given("bot"))
            .await?
            .map(|bot| format!("{}: {}\n\n{}", bot.name, bot.description, bot.instructions)),
        dashboards::SAVE_NAME if given("id").trim().is_empty() => return Ok(None),
        dashboards::SAVE_NAME | dashboards::DELETE_NAME => {
            let dashboard = user.get_dashboard(given("id").trim()).await?;
            dashboard.map(|row| format!("{}: {}", row.title, row.description))
        }
        listener::UPDATE | listener::DELETE => {
            let id = given("id").parse::<Uuid>().ok();
            let mut rows = user.listeners().await?.into_iter();
            let row = rows.find(|row| Some(row.id) == id);

            match row {
                Some(row) => {
                    let routines = user.list_crons().await?;
                    let routine = routines
                        .iter()
                        .find(|routine| routine.id.parse().ok() == Some(row.routine_id));
                    Some(format!(
                        "{}, turned {}: {}. Starts the routine {} for {}, at most {} times an hour.",
                        row.name,
                        if row.enabled { "on" } else { "off" },
                        row.source.addresses().join(" and "),
                        routine.map_or("(deleted)", |routine| &routine.label),
                        starts_for(&row.source, &row.rules),
                        row.wakes_per_hour,
                    ))
                }
                None => None,
            }
        }
        mcp_servers::SET_ICON => {
            let mut servers = user.list_custom_mcp().await?.into_iter();
            servers
                .find(|server| server.id == given("id").trim())
                .map(|server| server.name)
        }
        _ => return Ok(None),
    };

    Ok(Some(found.unwrap_or_else(|| {
        "Nothing was found by this name or ID.".to_owned()
    })))
}
