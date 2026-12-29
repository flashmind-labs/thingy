//! Tools that ask first in a run that another person's text can speak through: a
//! chat that somebody shared, a run that read one, or one that an outside event
//! started. There each call that keeps something for good, runs a command or acts
//! on a device or a page shows the user a card. That text can make the assistant
//! want what the user does not. Everywhere else these tools are as ever.

use super::{
    bots,
    connect::{keep_alive, mcp_servers},
    dashboards,
    devices::Devices,
    files::{documents, file},
    habits, memory, sessions,
    shell::{self, command_secrets::AllowFor},
    skills,
};
use crate::{
    account::user::User,
    agent::{live::LiveRun, shared_chat::is_marked},
    apps::permissions::{
        ASKS_FIRST, ApprovalPayload, Approved, Asker, CardAnswer, DENIED, SKIPPED, capitalize,
        shown_arguments,
    },
    invisible,
    protocol::{Approval, ApprovalField, Run},
    routines::{cron::CHANGING_TOOLS, waits::WAIT_FOR_USER},
    store::Store,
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
use serde_json::Value;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::time::timeout;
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
}

impl Speaks {
    /// Why the card asks.
    fn why(self) -> &'static str {
        match self {
            Self::SharedChat => "Someone shared this chat with you.",
            Self::ReadShared => "This chat read a chat that someone shared with you.",
            Self::Event => "An event from outside, such as an email, started this.",
        }
    }

    /// What the action of its cards ends with. The apps know the cards by it too.
    fn from(self) -> &'static str {
        match self {
            Self::SharedChat | Self::ReadShared => " from a shared chat",
            Self::Event => " from an outside event",
        }
    }
}

/// Whether `approval` is a card of a call that [`Guard`] stopped.
pub(crate) fn is_card(approval: &Approval) -> bool {
    [Speaks::SharedChat, Speaks::Event]
        .iter()
        .any(|speaks| approval.action.ends_with(speaks.from()))
}

/// What a call would do, as its card says it.
struct Change {
    app: &'static str,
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
        file::NAME => given("to").then_some(("Files", "save a file"))?,
        "open_app" => given("uri").then_some(("Phone", "open a link on your phone"))?,
        _ => return None,
    };
    Some(Change { app, action })
}

/// The tools `act` knows.
const ACTING: &[&str] = &[shell::NAME, sessions::SESSION, file::NAME, "open_app"];

/// The tools that press, type and choose on the user's Mac, in their Chrome and in
/// the server's browser. Each step goes by what the last look showed, so its card
/// waits while the run goes on. Looking, scrolling and opening a page do not ask.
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
        app,
        action: "take a step",
    })
}

/// Whether a yes to `tool` counts for one call only in a run that asks.
pub(crate) fn asks_each_time(tool: &str) -> bool {
    let steps = STEPS.iter().map(|(_, name)| name);
    let mut all = TOOLS
        .iter()
        .chain(CHANGING_TOOLS)
        .chain(ACTING)
        .chain(steps);
    all.any(|name| *name == tool)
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
    Some(Change { app, action })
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
    WAIT_FOR_USER,
    mcp_servers::SET_ICON,
];

/// The tools that read other chats, and so can bring in what another person
/// shared. Scripts call them too.
const READERS: &[&str] = &["chat_read", "chat_search"];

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
    /// Whose text the run has from its start; `None` for the user's own.
    pub(crate) from_start: Option<Speaks>,
    /// A tool gave the run text from a shared chat.
    pub(crate) read: AtomicBool,
}

impl Guard {
    /// Whose text can speak through the run now, when its calls must ask.
    fn speaks(&self) -> Option<Speaks> {
        match self.from_start {
            Some(Speaks::SharedChat) => Some(Speaks::SharedChat),
            _ if self.read.load(Ordering::Relaxed) => Some(Speaks::ReadShared),
            from_start => from_start,
        }
    }

    /// Puts the tools of `registry` that this is about behind the guard. No rule the
    /// user saved covers these calls: each asks. `steps` waits for the answers on
    /// [`STEPS`].
    pub(crate) fn wrap(
        self: &Arc<Self>,
        registry: &mut ToolRegistry,
        steps: Option<Arc<dyn Asker>>,
    ) {
        let mut put = |name: &str, does: Does| {
            if let Some(tool) = registry.get(name).cloned() {
                registry.register(Arc::new(self.watched(tool, does)));
            }
        };

        // A shared chat is one for good.
        if self.from_start != Some(Speaks::SharedChat) {
            READERS.iter().for_each(|name| put(name, Does::Reads));
        }

        for name in TOOLS.iter().chain(CHANGING_TOOLS).chain(ACTING) {
            put(name, Does::Changes(Answer::Resumes));
        }

        // Without anyone to wait for, the run has none of these.
        for (_, name) in STEPS {
            put(
                name,
                Does::Changes(steps.clone().map_or(Answer::Resumes, Answer::Waits)),
            );
        }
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
        let asks = matches!(does, Does::Changes(_)) && self.from_start.is_some();
        Watched {
            description: asks.then(|| {
                format!(
                    "{} A call that changes something: {ASKS_FIRST}",
                    tool.description()
                )
            }),
            tool,
            does,
            guard: self.clone(),
        }
    }

    /// The card of a call to `tool`, when it has to ask.
    async fn card(&self, tool: &dyn Tool, args: &Value) -> Result<Option<Approval>> {
        let name = tool.name();
        let Some(speaks) = self.speaks() else {
            return Ok(None);
        };
        let Some(change) = change(name, args)
            .or_else(|| act(name, args))
            .or_else(|| step(name))
        else {
            return Ok(None);
        };

        let mut fields = vec![field("Why", speaks.why().to_owned())];
        fields.extend(
            self.place(tool, args)
                .map(|(label, text)| field(label, invisible::shown(&text))),
        );
        fields.extend(self::fields(&self.store, &self.user, name, args).await?);
        Ok(Some(Approval {
            app: change.app.to_owned(),
            action: format!("{}{}", change.action, speaks.from()),
            fields,
            arguments: shown_arguments(&shown_value(args)),
        }))
    }

    /// Where a call to `tool` runs, as its arguments do not say it plainly.
    fn place(&self, tool: &dyn Tool, args: &Value) -> Option<(&'static str, String)> {
        let device = |args: &Value| {
            let device = args.get("device").and_then(Value::as_str);
            capitalize(
                &self
                    .devices
                    .place(device.filter(|name| !name.trim().is_empty())),
            )
        };
        let name = tool.name();

        match name {
            shell::NAME => Some(("Where", device(args))),
            file::NAME => Some(("Where", device(args.get("to")?))),
            sessions::SESSION => {
                let session = args.get("session").and_then(Value::as_str)?.parse().ok()?;
                let running = self.sessions.as_ref()?.running(session)?;
                Some(("Into", running))
            }
            _ => step(name).map(|_| ("Step", tool.humanize(args))),
        }
    }
}

/// Leaves only reading of what `registry` keeps for good, for a run that an outside event
/// started and that no routine of the user is behind.
pub(crate) fn only_reads(registry: &mut ToolRegistry, user: &Arc<User>) {
    if registry.contains(memory::NAME) {
        registry.register(memory::recall_tool(user));
    }

    for name in TOOLS.iter().chain(CHANGING_TOOLS) {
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

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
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
            Does::Changes(answer) => {
                if guard.approved.covers(id) {
                    return self.run(ctx).await;
                }

                let Some(approval) = guard.card(self.tool.as_ref(), &ctx.args).await? else {
                    return self.run(ctx).await;
                };
                let (asker, approved) = match answer {
                    Answer::Resumes => {
                        return Ok(ToolResult::interrupt(
                            id,
                            Arc::new(ApprovalPayload { approval }),
                        ));
                    }
                    Answer::Waits(asker) => (asker, None),
                    Answer::WaitsFor(asker, approved) => (asker, Some(approved)),
                };
                let asked = ask(asker.as_ref(), id, approval, ctx.cancel_token());

                if let Err(why) = keep_alive(&ctx, "Waiting for the user", asked).await {
                    return Ok(ToolResult::success(id, why));
                }

                if let Some(approved) = approved {
                    approved.allow(id, AllowFor::Once);
                }

                self.run(ctx).await
            }
        }
    }

    /// None when a card can wait inside the call: [`Self::run`] then times the tool alone.
    fn timeout_secs(&self) -> Option<u64> {
        match &self.does {
            Does::Changes(Answer::Waits(_) | Answer::WaitsFor(..)) => None,
            Does::Reads | Does::Changes(Answer::Resumes) => self.tool.timeout_secs(),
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

/// What the card shows: what the call changes, as it is now, then each argument
/// in full. The user can only allow what they can see, so what does not show is
/// written out.
async fn fields(
    store: &Store,
    user: &User,
    tool: &str,
    args: &Value,
) -> Result<Vec<ApprovalField>> {
    let mut fields = Vec::new();

    if let Some(now) = now(store, user, tool, args).await? {
        fields.push(field("Now", invisible::shown(&now)));
    }

    for (key, value) in args.as_object().into_iter().flatten() {
        if key == "action" || value.is_null() {
            continue;
        }

        // Before a list becomes JSON, which writes a line break as text.
        let text = match shown_value(value) {
            Value::String(text) => text,
            value => value.to_string(),
        };
        let label = capitalize(&key.replace('_', " "));
        fields.push(field(&invisible::shown(&label), text));
    }

    if tool == documents::INDEX && args.get("source").is_some_and(|source| !source.is_null()) {
        let note = "What the file holds is not shown here.";
        fields.push(field("Content", note.to_owned()));
    }

    Ok(fields)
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
        "cron_edit" | "cron_delete" | "routine_check" => {
            let id = match tool {
                "routine_check" => given("routine"),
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
