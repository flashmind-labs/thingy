//! Dedicated agent tools for creating, listing, and deleting persistent OpenUI
//! dashboards shown in the desktop left panel.

use crate::{
    account::user::User,
    store::{
        SaveDashboard,
        dashboards::{MAX_DESCRIPTION_CHARS, MAX_SOURCE_BYTES, MAX_TITLE_CHARS},
    },
};
use anyhow::Result;
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fmt::Write, sync::Arc};
use uuid::Uuid;

pub(crate) const SAVE_NAME: &str = "save_dashboard";
pub(crate) const LIST_NAME: &str = "list_dashboards";
pub(crate) const DELETE_NAME: &str = "delete_dashboard";

/// Validates OpenUI Lang source before persisting a dashboard so broken UI
/// never lands in the user's left panel.
pub(crate) fn validate_openui_source(source: &str) -> std::result::Result<(), String> {
    let trimmed = source.trim();

    if trimmed.is_empty() {
        return Err("source cannot be empty".to_owned());
    }

    if trimmed.len() > MAX_SOURCE_BYTES {
        return Err(format!(
            "source exceeds {MAX_SOURCE_BYTES} bytes ({} bytes)",
            trimmed.len()
        ));
    }

    let parsed = thingy_openui::parse(trimmed);
    let mut problems = Vec::new();

    if parsed.root.is_none() && parsed.root_expression.is_none() {
        problems.push("block has no valid root component (start with `root = Stack(...)`)".into());
    }

    if parsed.meta.incomplete {
        problems.push("source is incomplete (unclosed string, bracket or parenthesis)".into());
    }

    for name in &parsed.meta.unresolved {
        problems.push(format!("unresolved reference `{name}`"));
    }

    for err in &parsed.meta.errors {
        problems.push(err.message.clone());
    }

    if !problems.is_empty() {
        return Err(format!(
            "Invalid OpenUI source; fix and call `{SAVE_NAME}` again:\n- {}",
            problems.join("\n- ")
        ));
    }

    Ok(())
}

/// Creates or updates a persistent dashboard in the desktop left panel.
pub(crate) struct SaveDashboardTool {
    pub(crate) user: Arc<User>,
    pub(crate) chat: Option<Uuid>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    #[serde(default)]
    id: Option<String>,
    title: String,
    #[serde(default)]
    description: String,
    source: String,
}

#[async_trait]
impl Tool for SaveDashboardTool {
    fn name(&self) -> &str {
        SAVE_NAME
    }

    fn description(&self) -> &str {
        "Create or update a persistent interactive OpenUI dashboard that appears in the user's \
         desktop left panel and stays accessible anytime. Load the `openui` skill first for exact \
         component signatures (`Map`, `Pin`, `Image`, `Grid`, `Card`, `Stat`, `Table`, `BarChart`, \
         `$state`). Omit `id` to create a new dashboard; pass `id` to update an existing one in \
         place. The OpenUI `source` is validated before saving."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": {
                    "type": "string",
                    "description": "Existing dashboard id to update in place. Omit to create a new dashboard."
                },
                "title": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": MAX_TITLE_CHARS,
                    "description": "Short dashboard title shown in the left panel."
                },
                "description": {
                    "type": "string",
                    "maxLength": MAX_DESCRIPTION_CHARS,
                    "description": "Optional one-line summary shown under the title."
                },
                "source": {
                    "type": "string",
                    "minLength": 1,
                    "description": "Valid OpenUI Lang source (without ```openui fences), starting with `root = Stack(...)`."
                }
            },
            "required": ["title", "source"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, args: &Value) -> String {
        let verb = if args
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.trim().is_empty())
        {
            "Updating"
        } else {
            "Saving"
        };

        match args.get("title").and_then(Value::as_str).map(str::trim) {
            Some(title) if !title.is_empty() => format!("{verb} dashboard \"{title}\""),
            _ => format!("{verb} dashboard"),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let args: SaveArgs = match ctx.parse_args(SAVE_NAME) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        };

        if let Err(reason) = validate_openui_source(&args.source) {
            return Ok(ToolResult::failure(ctx.tool_call_id, reason));
        }

        let updating = args.id.as_deref().is_some_and(|id| !id.trim().is_empty());

        match self
            .user
            .save_dashboard(SaveDashboard {
                id: args.id.as_deref(),
                chat_id: self.chat,
                title: &args.title,
                description: &args.description,
                source: &args.source,
            })
            .await
        {
            Ok(row) => {
                let verb = if updating { "Updated" } else { "Saved" };
                Ok(ToolResult::success(
                    ctx.tool_call_id,
                    format!(
                        "{verb} dashboard \"{}\" (id: {}). It is now available in the Dashboards \
                         section of the left panel.",
                        row.title, row.id
                    ),
                ))
            }
            Err(error) => Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        }
    }
}

/// Lists the user's saved dashboards so the agent can inspect or update them.
pub(crate) struct ListDashboardsTool {
    pub(crate) user: Arc<User>,
}

#[async_trait]
impl Tool for ListDashboardsTool {
    fn name(&self) -> &str {
        LIST_NAME
    }

    fn description(&self) -> &str {
        "List the user's saved dashboards (id, title, description, last updated) so you can \
         update or delete one."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Listing dashboards".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let rows = self.user.list_dashboards().await?;

        if rows.is_empty() {
            return Ok(ToolResult::success(
                ctx.tool_call_id,
                "No saved dashboards yet.",
            ));
        }

        let mut out = String::from("Saved dashboards:");

        for row in rows {
            let _ = write!(
                out,
                "\n- {} (id: {}, updated: {})",
                row.title,
                row.id,
                row.updated_at.to_rfc3339()
            );

            if !row.description.is_empty() {
                let _ = write!(out, ": {}", row.description);
            }
        }

        Ok(ToolResult::success(ctx.tool_call_id, out))
    }
}

/// Deletes a saved dashboard owned by the user.
pub(crate) struct DeleteDashboardTool {
    pub(crate) user: Arc<User>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteArgs {
    id: String,
}

#[async_trait]
impl Tool for DeleteDashboardTool {
    fn name(&self) -> &str {
        DELETE_NAME
    }

    fn description(&self) -> &str {
        "Delete one of the user's saved dashboards by id."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": {
                    "type": "string",
                    "minLength": 1,
                    "description": "The dashboard id returned by save_dashboard or list_dashboards."
                }
            },
            "required": ["id"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Deleting dashboard".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let args: DeleteArgs = match ctx.parse_args(DELETE_NAME) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        };
        let id = args.id.trim();

        if id.is_empty() {
            return Ok(ToolResult::failure(ctx.tool_call_id, "id cannot be empty"));
        }

        if self.user.delete_dashboard(id).await? {
            Ok(ToolResult::success(
                ctx.tool_call_id,
                format!("Deleted dashboard {id}."),
            ))
        } else {
            Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("No dashboard with id \"{id}\"."),
            ))
        }
    }
}

#[cfg(test)]
#[path = "../tests/tools_dashboards.rs"]
mod tests;
