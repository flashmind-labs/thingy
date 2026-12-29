//! Tools that change what Thingy keeps for the user, in a chat that another
//! person shared: there each such call shows the user a card first. The text of
//! that person can make the assistant want to keep something the user does not.

use super::{bots, connect::mcp_servers, dashboards, files::documents, habits, memory, skills};
use crate::{
    account::user::User,
    apps::permissions::{ASKS_FIRST, ApprovalPayload, Approved, capitalize, shown_arguments},
    protocol::{Approval, ApprovalField},
    routines::cron::CHANGING_TOOLS,
};
use anyhow::Result;
use async_trait::async_trait;
use flashmind::types::{
    ToolRegistry,
    tool::{Tool, ToolContext, ToolResult},
};
use serde_json::Value;
use std::sync::Arc;

/// The most characters of one argument that a field shows; the card has every
/// argument in full besides.
const MAX_FIELD_CHARS: usize = 10_000;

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
    mcp_servers::SET_ICON,
];

/// Makes the calls in `registry` that change something for good ask the user
/// first, each time: no rule the user saved covers them. `approved` holds the
/// calls they just allowed.
pub(crate) fn ask_first(registry: &mut ToolRegistry, user: &Arc<User>, approved: &Approved) {
    for name in TOOLS.iter().chain(CHANGING_TOOLS) {
        if let Some(tool) = registry.get(name).cloned() {
            registry.register(Arc::new(AsksFirst {
                description: format!(
                    "{} A call that changes something: {ASKS_FIRST}",
                    tool.description()
                ),
                tool,
                user: user.clone(),
                approved: approved.clone(),
            }));
        }
    }
}

struct AsksFirst {
    tool: Arc<dyn Tool>,
    description: String,
    user: Arc<User>,
    approved: Approved,
}

#[async_trait]
impl Tool for AsksFirst {
    fn name(&self) -> &str {
        self.tool.name()
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        self.tool.parameters()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;

        match change(self.name(), &ctx.args) {
            Some(change) if !self.approved.covers(id) => {
                let approval = Approval {
                    app: change.app.to_owned(),
                    action: format!("{} from a shared chat", change.action),
                    fields: fields(&self.user, self.name(), &ctx.args).await?,
                    arguments: shown_arguments(&ctx.args),
                };
                Ok(ToolResult::interrupt(
                    id,
                    Arc::new(ApprovalPayload { approval }),
                ))
            }
            _ => self.tool.execute(ctx).await,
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

/// What the card shows: what the call names by its id, as it is now, then each
/// argument as the call gives it.
async fn fields(user: &User, tool: &str, args: &Value) -> Result<Vec<ApprovalField>> {
    let now = now(user, tool, args).await?;
    let given = args.as_object().into_iter().flatten();
    let given = given
        .filter(|(key, value)| *key != "action" && !value.is_null())
        .map(|(key, value)| {
            let text = match value {
                Value::String(text) => text.clone(),
                value => value.to_string(),
            };
            (capitalize(&key.replace('_', " ")), text)
        });
    Ok(now
        .map(|text| ("Now".to_owned(), text))
        .into_iter()
        .chain(given)
        .map(|(label, text)| ApprovalField {
            label,
            value: match text.char_indices().nth(MAX_FIELD_CHARS) {
                Some((end, _)) => {
                    format!("{}... (cut: all parameters show the rest)", &text[..end])
                }
                None => text,
            },
            item: None,
            email: None,
        })
        .collect())
}

/// What the call changes or deletes, as it is now, when it gives only an id.
async fn now(user: &User, tool: &str, args: &Value) -> Result<Option<String>> {
    let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::trim);
    let id = match tool {
        documents::FORGET => text("document_id"),
        "routine_check" => text("routine"),
        _ => text("id"),
    };
    let Some(id) = id else {
        return Ok(None);
    };

    Ok(match tool {
        memory::NAME => {
            let rows = user.memories_by_ids(&[id.to_owned()]).await?;
            rows.into_iter().next().map(|row| row.content)
        }
        "cron_edit" | "cron_delete" | "routine_check" => {
            let mut routines = user.list_crons().await?.into_iter();
            routines
                .find(|routine| routine.id == id)
                .map(|routine| format!("{}: {}", routine.label, routine.prompt))
        }
        documents::FORGET => {
            let mut documents = user.documents().await?.into_iter();
            documents.find(|row| row.id == id).map(|row| row.name)
        }
        bots::UPDATE | bots::DELETE => user
            .get_bot(id)
            .await?
            .map(|bot| format!("{}: {}", bot.name, bot.instructions)),
        dashboards::SAVE_NAME | dashboards::DELETE_NAME => {
            user.get_dashboard(id).await?.map(|row| row.title)
        }
        _ => None,
    })
}
