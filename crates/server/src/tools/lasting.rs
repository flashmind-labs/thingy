//! Tools that change what Thingy keeps for the user, in a chat that another
//! person shared or a turn that read one: there each such call shows the user a
//! card first. The text of that person can make the assistant want to keep
//! something the user does not.

use super::{bots, connect::mcp_servers, dashboards, files::documents, habits, memory, skills};
use crate::{
    account::user::User,
    agent::{live::LiveRun, shared_chat::is_marked},
    apps::permissions::{ASKS_FIRST, ApprovalPayload, Approved, capitalize, shown_arguments},
    invisible,
    protocol::{Approval, ApprovalField, Run},
    routines::{cron::CHANGING_TOOLS, waits::WAIT_FOR_USER},
    store::Store,
};
use anyhow::Result;
use async_trait::async_trait;
use flashmind::types::{
    ToolRegistry,
    tool::{Tool, ToolContext, ToolResult},
};
use serde_json::Value;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

/// What the action of each card ends with. The apps know these cards by it too.
const FROM_SHARED: &str = " from a shared chat";

/// Whether `approval` is a card of a call that `ask_first` stopped.
pub(crate) fn is_card(approval: &Approval) -> bool {
    approval.action.ends_with(FROM_SHARED)
}

/// What a call changes for good, as its card says it.
struct Change {
    app: &'static str,
    /// Such as "save a memory". The card adds where it comes from.
    action: &'static str,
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

/// When the calls of a turn that change something for good ask the user.
pub(crate) enum Asks {
    /// Each time: the chat is one that another person shared.
    Always,
    /// Once a tool gave `run` text from such a chat, which `read` says one did. The apps that
    /// follow the run on `live` are told then.
    AfterReading {
        run: Run,
        live: Option<Arc<LiveRun>>,
        read: bool,
    },
}

/// Makes the calls in `registry` that change something for good ask the user
/// first, when `asks` says so and each time: no rule the user saved covers them.
/// `approved` holds the calls they just allowed.
pub(crate) fn ask_first(
    registry: &mut ToolRegistry,
    store: &Store,
    user: &Arc<User>,
    approved: &Approved,
    asks: Asks,
) {
    let always = matches!(asks, Asks::Always);
    let shared = Arc::new(AtomicBool::new(match asks {
        Asks::Always => true,
        Asks::AfterReading { read, .. } => read,
    }));

    if let Asks::AfterReading { run, live, .. } = asks {
        for name in READERS {
            if let Some(tool) = registry.get(name).cloned() {
                registry.register(Arc::new(Watched {
                    tool,
                    does: Does::Reads {
                        store: store.clone(),
                        run: run.clone(),
                        live: live.clone(),
                    },
                    description: None,
                    shared: shared.clone(),
                }));
            }
        }
    }

    for name in TOOLS.iter().chain(CHANGING_TOOLS) {
        if let Some(tool) = registry.get(name).cloned() {
            registry.register(Arc::new(Watched {
                // A turn that may never ask offers its tools as ever.
                description: always.then(|| {
                    format!(
                        "{} A call that changes something: {ASKS_FIRST}",
                        tool.description()
                    )
                }),
                tool,
                does: Does::Changes {
                    store: store.clone(),
                    user: user.clone(),
                    approved: approved.clone(),
                    why: match always {
                        true => "Someone shared this chat with you.",
                        false => "This chat read a chat that someone shared with you.",
                    },
                },
                shared: shared.clone(),
            }));
        }
    }
}

/// A tool of a turn, as `ask_first` puts it in the registry.
struct Watched {
    tool: Arc<dyn Tool>,
    does: Does,
    /// In place of the tool's own.
    description: Option<String>,
    /// The turn holds text that another person shared.
    shared: Arc<AtomicBool>,
}

enum Does {
    Reads {
        store: Store,
        run: Run,
        live: Option<Arc<LiveRun>>,
    },
    Changes {
        store: Store,
        user: Arc<User>,
        approved: Approved,
        /// Why it asks, as the card says it.
        why: &'static str,
    },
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

        match &self.does {
            Does::Reads { store, run, live } => {
                let result = self.tool.execute(ctx).await?;

                // Saved before the model gets the text, so however the run ends, what
                // carries it on knows.
                if is_marked(&result.output()) && !self.shared.load(Ordering::Relaxed) {
                    store.note_read_shared(run).await?;
                    self.shared.store(true, Ordering::Relaxed);

                    if let Some(live) = live {
                        live.tell_read_shared();
                    }
                }

                Ok(result)
            }
            Does::Changes {
                store,
                user,
                approved,
                why,
            } => match change(self.name(), &ctx.args) {
                Some(change) if self.shared.load(Ordering::Relaxed) && !approved.covers(id) => {
                    let mut fields = fields(store, user, self.name(), &ctx.args).await?;
                    fields.insert(0, field("Why", (*why).to_owned()));
                    let approval = Approval {
                        app: change.app.to_owned(),
                        action: format!("{}{FROM_SHARED}", change.action),
                        fields,
                        arguments: shown_arguments(&shown_value(&ctx.args)),
                    };
                    Ok(ToolResult::interrupt(
                        id,
                        Arc::new(ApprovalPayload { approval }),
                    ))
                }
                _ => self.tool.execute(ctx).await,
            },
        }
    }

    fn timeout_secs(&self) -> Option<u64> {
        self.tool.timeout_secs()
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
