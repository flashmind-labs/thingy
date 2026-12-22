//! Dedicated agent tools for creating, listing, and deleting the persistent
//! dashboards shown in the desktop left panel.

use crate::{
    account::user::User,
    protocol::DashboardFormat,
    store::{
        DashboardQuery, SaveDashboard,
        dashboards::{MAX_DESCRIPTION_CHARS, MAX_TITLE_CHARS},
    },
    tools::dashboard_query,
};
use anyhow::Result;
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashSet, fmt::Write, sync::Arc};
use uuid::Uuid;

pub(crate) const SAVE_NAME: &str = "save_dashboard";
pub(crate) const LIST_NAME: &str = "list_dashboards";
pub(crate) const DELETE_NAME: &str = "delete_dashboard";

/// Most queries one dashboard declares.
const MAX_QUERIES: usize = 50;
const MAX_QUERY_NAME_CHARS: usize = 60;

/// Creates or updates a persistent dashboard in the desktop left panel.
pub(crate) struct SaveDashboardTool {
    pub(crate) user: Arc<User>,
    pub(crate) chat: Option<Uuid>,
    /// Whether it saves web pages. A page runs scripts that reach the internet, so a turn on
    /// text anyone can send never writes one, as it saves no other file.
    pub(crate) pages: bool,
}

/// The formats a save names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SaveFormat {
    Openui,
    Html,
}

impl From<SaveFormat> for DashboardFormat {
    fn from(format: SaveFormat) -> Self {
        match format {
            SaveFormat::Openui => Self::Openui,
            SaveFormat::Html => Self::Html,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    #[serde(default)]
    id: Option<String>,
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    format: Option<SaveFormat>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    queries: Option<Vec<DashboardQuery>>,
}

impl SaveArgs {
    fn id(&self) -> Option<&str> {
        self.id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
    }
}

/// Checks the names in `queries`: the page asks for each by its own.
fn check_names(queries: &[DashboardQuery]) -> std::result::Result<(), String> {
    if queries.len() > MAX_QUERIES {
        return Err(format!("declare at most {MAX_QUERIES} queries"));
    }

    let mut names = HashSet::new();

    for DashboardQuery { name, .. } in queries {
        if name.trim().is_empty() || name.chars().count() > MAX_QUERY_NAME_CHARS {
            return Err(format!(
                "a query name must be between 1 and {MAX_QUERY_NAME_CHARS} characters"
            ));
        }

        if !names.insert(name) {
            return Err(format!("two queries are named \"{name}\""));
        }
    }

    Ok(())
}

impl SaveDashboardTool {
    /// Why the save `args` asks for is refused, if it is.
    async fn refusal(&self, args: &SaveArgs) -> Result<Option<String>> {
        let kept = match args.id() {
            Some(id) => self.user.get_dashboard(id).await?.map(|row| row.format),
            None => None,
        };
        let format = args.format.map(DashboardFormat::from).or(kept);
        let page = format == Some(DashboardFormat::Html);

        if !self.pages && (page || kept == Some(DashboardFormat::Html)) {
            return Ok(Some(
                "Not done: this turn started from incoming text, not from the user, so it never \
                 saves a web page."
                    .to_owned(),
            ));
        }

        let queries = args.queries.as_deref().unwrap_or_default();

        if !queries.is_empty() && !page {
            return Ok(Some(
                "`queries` are for the html format; OpenUI source uses `Query(...)`.".to_owned(),
            ));
        }

        if let Err(reason) = check_names(queries) {
            return Ok(Some(reason));
        }

        for query in queries {
            if let Err(error) = dashboard_query::check(&self.user, &query.tool).await {
                return Ok(Some(format!("Query \"{}\": {error}", query.name)));
            }
        }

        Ok(None)
    }
}

#[async_trait]
impl Tool for SaveDashboardTool {
    fn name(&self) -> &str {
        SAVE_NAME
    }

    fn description(&self) -> &str {
        "Create or update a persistent interactive dashboard that appears in the user's desktop \
         left panel and stays accessible anytime. Prefer the `openui` format, which matches the \
         app and also shows on the phone; use `html` when OpenUI cannot draw what is needed or \
         the user asks for a web page. Load the `openui` skill first, or `web-dashboard` for \
         html. Omit `id` to create a dashboard; pass \
         `id` to update one in place. Each dashboard has a folder, given in the result: to change \
         a file there, edit it and call this again with `id` and no `source`."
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
                    "description": "Optional one-line summary shown under the title. Omit on an update to keep it."
                },
                "format": {
                    "type": "string",
                    "enum": ["openui", "html"],
                    "description": "What `source` is. Default openui, or the dashboard's own on an update."
                },
                "source": {
                    "type": "string",
                    "minLength": 1,
                    "description": "openui: valid OpenUI Lang (without ```openui fences), starting with `root = Stack(...)`. html: the whole index.html, usually with its CSS and JS inline. Omit on an update to keep the files in the folder as they are."
                },
                "queries": {
                    "type": "array",
                    "maxItems": MAX_QUERIES,
                    "description": "html only: every read-only query the page may run, with fixed arguments. The page gets nothing else from the user's apps, and can send what it gets anywhere, so declare only what it shows. Omit on an update to keep them.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": {
                                "type": "string",
                                "minLength": 1,
                                "maxLength": MAX_QUERY_NAME_CHARS,
                                "description": "What the page calls it: `thingy.data(name)`."
                            },
                            "tool": {
                                "type": "string",
                                "minLength": 1,
                                "description": "fetch_json, stock_quote, list_routines, list_places, or a read-only tool of a connected app."
                            },
                            "arguments": {
                                "type": "object",
                                "description": "The tool's arguments."
                            }
                        },
                        "required": ["name", "tool"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["title"],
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

        if let Some(reason) = self.refusal(&args).await? {
            return Ok(ToolResult::failure(ctx.tool_call_id, reason));
        }

        let verb = if args.id().is_some() {
            "Updated"
        } else {
            "Saved"
        };
        let saved = self
            .user
            .save_dashboard(SaveDashboard {
                id: args.id(),
                chat_id: self.chat,
                title: &args.title,
                description: args.description.as_deref(),
                format: args.format.map(Into::<DashboardFormat>::into),
                source: args.source.as_deref(),
                queries: args.queries.clone(),
            })
            .await;

        match saved {
            Ok(row) => {
                let mut said = format!(
                    "{verb} dashboard \"{}\" (id: {}). It is now available in the Dashboards \
                     section of the left panel.",
                    row.title, row.id
                );

                if let Some(folder) = &row.folder {
                    let _ = write!(said, " Its folder: {}", folder.display());
                }

                Ok(ToolResult::success(ctx.tool_call_id, said))
            }
            Err(error) => Ok(ToolResult::failure(ctx.tool_call_id, format!("{error:#}"))),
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
        "List the user's saved dashboards (id, title, format, folder, description, last updated) so \
         you can update or delete one."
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
                "\n- {} (id: {}, format: {}, updated: {})",
                row.title,
                row.id,
                row.format,
                row.updated_at.to_rfc3339()
            );

            if !row.description.is_empty() {
                let _ = write!(out, ": {}", row.description);
            }

            if let Some(folder) = &row.folder {
                let _ = write!(out, "\n  Folder: {}", folder.display());
            }

            for query in &row.queries {
                let _ = write!(out, "\n  Query {}: {}", query.name, query.tool);
            }

            if let Some(problem) = &row.problem {
                let _ = write!(
                    out,
                    "\n  Its file is broken, so the last good one is shown. {problem}"
                );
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
        "Delete one of the user's saved dashboards by id, with its folder."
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
