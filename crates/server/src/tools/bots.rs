//! Tools for Thingy to inspect, create, update, and delete user-defined custom bots.

use crate::{
    account::user::User,
    app::App,
    store::{AVATAR_COLORS, BotRow, BotTool, NewBot, UpdateBot},
};
use anyhow::Result;
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) const LIST: &str = "bot_list";
pub(crate) const CREATE: &str = "bot_create";
pub(crate) const UPDATE: &str = "bot_update";
pub(crate) const DELETE: &str = "bot_delete";
pub(crate) const CALL: &str = "bot_call";

pub(crate) struct ListBotsTool {
    pub(crate) user: Arc<User>,
}

pub(crate) struct CreateBotTool {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
}

pub(crate) struct UpdateBotTool {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
}

pub(crate) struct DeleteBotTool {
    pub(crate) user: Arc<User>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateBotArgs {
    name: String,
    #[serde(default)]
    description: String,
    instructions: String,
    avatar_color: Option<String>,
    model: Option<String>,
    #[serde(default)]
    apps: Vec<String>,
    #[serde(default)]
    mcp_servers: Vec<String>,
    builtin_tools: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateBotArgs {
    bot: String,
    name: Option<String>,
    description: Option<String>,
    instructions: Option<String>,
    avatar_color: Option<String>,
    model: Option<String>,
    #[serde(default)]
    clear_model: bool,
    apps: Option<Vec<String>>,
    mcp_servers: Option<Vec<String>>,
    builtin_tools: Option<Vec<String>>,
    enabled: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteBotArgs {
    bot: String,
}

fn builtin_enum_values() -> Vec<&'static str> {
    BotTool::ALL.iter().map(AsRef::as_ref).collect()
}

fn default_builtins() -> Vec<String> {
    BotTool::DEFAULTS
        .iter()
        .map(|tool| tool.as_ref().to_owned())
        .collect()
}

fn format_bot(bot: &BotRow) -> String {
    let mut lines = vec![format!("### {} (`{}`)", bot.name, bot.id)];

    if !bot.description.trim().is_empty() {
        lines.push(bot.description.trim().to_owned());
    }

    let mut meta = vec![format!("enabled: {}", bot.enabled)];

    if let Some(model) = &bot.model {
        meta.push(format!("model: {model}"));
    }

    if !bot.avatar_color.trim().is_empty() {
        meta.push(format!("avatar_color: {}", bot.avatar_color));
    }

    if !bot.apps.is_empty() {
        meta.push(format!("apps: {}", bot.apps.join(", ")));
    }

    if !bot.mcp_servers.is_empty() {
        meta.push(format!("mcp_servers: {}", bot.mcp_servers.join(", ")));
    }

    if !bot.builtin_tools.is_empty() {
        meta.push(format!("builtin_tools: {}", bot.builtin_tools.join(", ")));
    }

    lines.push(format!("- {}", meta.join(" | ")));
    lines.push(format!("Instructions:\n{}", bot.instructions));
    lines.join("\n")
}

fn validate_model(app: &App, model: Option<&str>) -> std::result::Result<Option<String>, String> {
    let Some(raw) = model.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };

    if app.models.find(raw).is_none() {
        return Err(format!(
            "Unknown model '{raw}'. Leave model unset to use the server default."
        ));
    }

    Ok(Some(raw.to_owned()))
}

#[async_trait]
impl Tool for ListBotsTool {
    fn name(&self) -> &str {
        LIST
    }

    fn description(&self) -> &str {
        "List the user's custom bots, including their id, name, description, instructions, \
         allowed apps, MCP servers, built-in tools, and enabled state."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        })
    }

    fn concurrent(&self) -> bool {
        true
    }

    fn humanize(&self, _args: &Value) -> String {
        "Listing bots".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        if let Err(err) = serde_json::from_value::<EmptyArgs>(ctx.args.clone()) {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("Invalid arguments: {err}"),
            ));
        }

        let bots = self.user.list_bots().await?;
        let text = if bots.is_empty() {
            "No custom bots.".to_owned()
        } else {
            bots.iter().map(format_bot).collect::<Vec<_>>().join("\n\n")
        };
        Ok(ToolResult::success(ctx.tool_call_id, text))
    }
}

#[async_trait]
impl Tool for CreateBotTool {
    fn name(&self) -> &str {
        CREATE
    }

    fn description(&self) -> &str {
        "Create a custom bot with a persona, goal, and scoped access to specific apps, \
         custom MCP servers, and built-in tools."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": 80,
                    "description": "Unique display name for the bot."
                },
                "description": {
                    "type": "string",
                    "maxLength": 300,
                    "description": "Short one-line summary of the bot's purpose."
                },
                "instructions": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": 8000,
                    "description": "Persona, goal, rules, and workflow instructions for the bot."
                },
                "avatar_color": {
                    "type": "string",
                    "enum": AVATAR_COLORS,
                    "description": "Optional avatar accent color."
                },
                "model": {
                    "type": "string",
                    "description": "Optional model id override; omit to use the default model."
                },
                "apps": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Connected app slugs this bot may access (for example gmail, fastmail)."
                },
                "mcp_servers": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Custom MCP server ids this bot may access (for example mcp_linear)."
                },
                "builtin_tools": {
                    "type": "array",
                    "items": { "type": "string", "enum": builtin_enum_values() },
                    "description": "Built-in capability groups enabled for this bot. Defaults to ['memory', 'web']."
                }
            },
            "required": ["name", "instructions"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("name").and_then(Value::as_str) {
            Some(name) if !name.trim().is_empty() => format!("Creating bot {}", name.trim()),
            _ => "Creating bot".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let args: CreateBotArgs = match serde_json::from_value(ctx.args.clone()) {
            Ok(args) => args,
            Err(err) => {
                return Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    format!("Invalid arguments: {err}"),
                ));
            }
        };

        let model = match validate_model(&self.app, args.model.as_deref()) {
            Ok(model) => model,
            Err(message) => return Ok(ToolResult::failure(ctx.tool_call_id, message)),
        };

        let builtin_tools = args.builtin_tools.unwrap_or_else(default_builtins);
        let created = match self
            .user
            .create_bot(NewBot {
                name: &args.name,
                description: &args.description,
                instructions: &args.instructions,
                avatar_color: args.avatar_color.as_deref(),
                model: model.as_deref(),
                apps: &args.apps,
                mcp_servers: &args.mcp_servers,
                builtin_tools: &builtin_tools,
            })
            .await
        {
            Ok(bot) => bot,
            Err(err) => return Ok(ToolResult::failure(ctx.tool_call_id, err.to_string())),
        };

        Ok(ToolResult::success(
            ctx.tool_call_id,
            format!("Created bot:\n\n{}", format_bot(&created)),
        ))
    }
}

#[async_trait]
impl Tool for UpdateBotTool {
    fn name(&self) -> &str {
        UPDATE
    }

    fn description(&self) -> &str {
        "Update an existing custom bot's name, persona instructions, model, allowed apps, \
         MCP servers, built-in tools, or enabled state."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "bot": {
                    "type": "string",
                    "minLength": 1,
                    "description": "The bot's id or current name."
                },
                "name": { "type": "string", "minLength": 1, "maxLength": 80 },
                "description": { "type": "string", "maxLength": 300 },
                "instructions": { "type": "string", "maxLength": 8000 },
                "avatar_color": { "type": "string", "enum": AVATAR_COLORS },
                "model": { "type": "string" },
                "clear_model": { "type": "boolean" },
                "apps": { "type": "array", "items": { "type": "string" } },
                "mcp_servers": { "type": "array", "items": { "type": "string" } },
                "builtin_tools": {
                    "type": "array",
                    "items": { "type": "string", "enum": builtin_enum_values() }
                },
                "enabled": { "type": "boolean" }
            },
            "required": ["bot"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("bot").and_then(Value::as_str) {
            Some(bot) if !bot.trim().is_empty() => format!("Updating bot {}", bot.trim()),
            _ => "Updating bot".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let args: UpdateBotArgs = match serde_json::from_value(ctx.args.clone()) {
            Ok(args) => args,
            Err(err) => {
                return Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    format!("Invalid arguments: {err}"),
                ));
            }
        };

        let Some(existing) = self.user.find_bot(&args.bot).await? else {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("Bot '{}' not found.", args.bot),
            ));
        };

        let model_owned = if args.clear_model {
            Some(None)
        } else if args.model.is_some() {
            match validate_model(&self.app, args.model.as_deref()) {
                Ok(model) => Some(model),
                Err(message) => return Ok(ToolResult::failure(ctx.tool_call_id, message)),
            }
        } else {
            None
        };

        let updated = match self
            .user
            .update_bot(
                &existing.id,
                UpdateBot {
                    memory_edit: None,
                    name: args.name.as_deref(),
                    description: args.description.as_deref(),
                    instructions: args.instructions.as_deref(),
                    avatar_color: args.avatar_color.as_deref(),
                    model: model_owned.as_ref().map(|opt| opt.as_deref()),
                    apps: args.apps.as_deref(),
                    mcp_servers: args.mcp_servers.as_deref(),
                    builtin_tools: args.builtin_tools.as_deref(),
                    enabled: args.enabled,
                },
            )
            .await
        {
            Ok(Some(bot)) => bot,
            Ok(None) => return Ok(ToolResult::failure(ctx.tool_call_id, "Bot not found.")),
            Err(err) => return Ok(ToolResult::failure(ctx.tool_call_id, err.to_string())),
        };

        Ok(ToolResult::success(
            ctx.tool_call_id,
            format!("Updated bot:\n\n{}", format_bot(&updated)),
        ))
    }
}

#[async_trait]
impl Tool for DeleteBotTool {
    fn name(&self) -> &str {
        DELETE
    }

    fn description(&self) -> &str {
        "Delete a custom bot by id or name. Existing chats from the bot remain available as regular chats."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "bot": {
                    "type": "string",
                    "minLength": 1,
                    "description": "The bot's id or name."
                }
            },
            "required": ["bot"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("bot").and_then(Value::as_str) {
            Some(bot) if !bot.trim().is_empty() => format!("Deleting bot {}", bot.trim()),
            _ => "Deleting bot".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let args: DeleteBotArgs = match serde_json::from_value(ctx.args.clone()) {
            Ok(args) => args,
            Err(err) => {
                return Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    format!("Invalid arguments: {err}"),
                ));
            }
        };

        let Some(existing) = self.user.find_bot(&args.bot).await? else {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("Bot '{}' not found.", args.bot),
            ));
        };

        self.user.delete_bot(&existing.id).await?;
        Ok(ToolResult::success(
            ctx.tool_call_id,
            format!("Deleted bot {} (`{}`).", existing.name, existing.id),
        ))
    }
}

pub(crate) struct BotMemoryTool {
    pub user: Arc<User>,
    pub bot_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BotMemory {
    topic: String,
    note: String,
}

#[async_trait]
impl Tool for BotMemoryTool {
    fn name(&self) -> &str {
        "bot_memory"
    }

    fn description(&self) -> &str {
        "Save a lasting preference or correction from the user for this bot across its chats. Use a short stable topic. Replace its note or pass an empty note to forget it. Never save secrets or copy assistant memories. The assistant memory tool is read-only."
    }

    fn parameters(&self) -> Value {
        json!({"type":"object","additionalProperties":false,"required":["topic","note"],
            "properties":{"topic":{"type":"string","minLength":1,"maxLength":60},
            "note":{"type":"string","maxLength":500}}})
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let call = ctx.tool_call_id;
        let Ok(input) = serde_json::from_value::<BotMemory>(ctx.args.clone()) else {
            return Ok(ToolResult::failure(
                call,
                "Supply only topic and note as text.",
            ));
        };
        let topic = input.topic.trim();
        let note = input.note.trim();

        if topic.is_empty()
            || input.topic.chars().count() > 60
            || input.note.chars().count() > 500
            || topic.contains('\0')
            || note.contains('\0')
            || (note.is_empty() && !input.note.is_empty())
        {
            return Ok(ToolResult::failure(
                call,
                "Use a topic of 1-60 characters and a note of up to 500 characters. Use an empty string to forget.",
            ));
        }

        if !self.user.save_bot_memory(&self.bot_id, topic, note).await? {
            return Ok(ToolResult::failure(
                call,
                "Bot unavailable or memory full. Shorten existing notes.",
            ));
        }

        Ok(ToolResult::success(
            call,
            "Updated this bot's private memory.",
        ))
    }
}
