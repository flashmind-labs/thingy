//! Agent tools to list, create and delete Composio app triggers (webhooks) on
//! the user's connected Composio apps.
//!
//! Listing trigger types and active trigger instances is read-only. Creating
//! and deleting trigger instances require user approval each time and are
//! unavailable on turns from untrusted external text.

use crate::{
    account::user::User,
    apps::{
        connected_accounts,
        permissions::{self, ApprovalPayload},
        valid_slug,
    },
    protocol::{Approval, ApprovalField},
};
use anyhow::Result;
use async_trait::async_trait;
use flashmind::{
    tools::composio::{ComposioClient, ComposioTriggerInstance, ComposioTriggerType},
    types::tool::{Tool, ToolContext, ToolResult},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{collections::HashSet, sync::Arc};

pub(crate) const LIST: &str = "list_app_triggers";
pub(crate) const CREATE: &str = "create_app_trigger";
pub(crate) const DELETE: &str = "delete_app_trigger";

const APP_NAME: &str = "App triggers";
const CREATE_ACTION: &str = "create an app trigger";
const DELETE_ACTION: &str = "delete an app trigger";

const MAX_TRIGGER_TYPES: usize = 30;
const MAX_SCHEMA_CHARS: usize = 600;
const MAX_SLUG_LEN: usize = 128;

const NOT_CONFIGURED: &str = "Composio is not configured for this user. Ask the user to add their \
    Composio Platform API key under Settings > Apps > Integrations first.";

const UNTRUSTED: &str = "Not done: this turn started from untrusted external text, so it cannot \
    create or delete app triggers. Tell the user they can ask for it themselves.";

pub(crate) struct ListAppTriggersTool {
    pub(crate) user: Arc<User>,
}

pub(crate) struct CreateAppTriggerTool {
    pub(crate) user: Arc<User>,
    pub(crate) approved: Option<String>,
    pub(crate) untrusted: bool,
}

pub(crate) struct DeleteAppTriggerTool {
    pub(crate) user: Arc<User>,
    pub(crate) approved: Option<String>,
    pub(crate) untrusted: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    #[serde(default)]
    app: Option<String>,
    #[serde(default)]
    include_disabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateArgs {
    app: String,
    trigger_slug: String,
    #[serde(default)]
    connected_account_id: Option<String>,
    #[serde(default)]
    config: Option<Map<String, Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteArgs {
    trigger_id: String,
}

fn valid_trigger_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= MAX_SLUG_LEN
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn approval_field(label: &str, value: impl Into<String>) -> ApprovalField {
    ApprovalField {
        label: label.to_owned(),
        value: value.into(),
        item: None,
        email: None,
    }
}

fn compact_json(value: &Value, max_chars: usize) -> String {
    let raw = serde_json::to_string(value).unwrap_or_default();

    if raw.chars().count() <= max_chars {
        return raw;
    }

    let mut cut: String = raw.chars().take(max_chars.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

fn format_instance(instance: &ComposioTriggerInstance) -> String {
    let slug = instance.trigger_name.as_deref().unwrap_or("unknown");
    let status = instance.status.as_deref().unwrap_or("active");
    let account = instance
        .connected_account_id
        .as_deref()
        .unwrap_or("unknown");
    let mut line = format!(
        "- {slug} (id: {}, status: {status}, account: {account})",
        instance.id
    );

    if let Some(obj) = instance.config.as_object()
        && !obj.is_empty()
    {
        line.push_str(&format!(
            "\n  config: {}",
            compact_json(&instance.config, MAX_SCHEMA_CHARS)
        ));
    }

    line
}

fn format_trigger_type(tt: &ComposioTriggerType) -> String {
    let title = tt
        .display_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .map_or_else(
            || tt.slug.clone(),
            |name| format!("{} ({})", tt.slug, name.trim()),
        );
    let mut lines = vec![format!("- {title}")];

    if let Some(desc) = tt
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        lines.push(format!("  {desc}"));
    }

    if !tt.config_schema.is_null() {
        let schema = compact_json(&tt.config_schema, MAX_SCHEMA_CHARS);
        if schema != "{}" {
            lines.push(format!("  config_schema: {schema}"));
        }
    }

    lines.join("\n")
}

/// Active triggers belonging to `user`'s own connected accounts.
async fn user_triggers(
    client: &ComposioClient,
    user: &User,
    include_disabled: bool,
) -> Result<(Vec<ComposioTriggerInstance>, HashSet<String>)> {
    let accounts = connected_accounts(client, user.external_id()).await?;
    let account_ids: HashSet<String> = accounts.into_iter().map(|a| a.id).collect();

    if account_ids.is_empty() {
        return Ok((Vec::new(), account_ids));
    }

    let page = client.list_triggers(include_disabled, None).await?;
    let mine = page
        .items
        .into_iter()
        .filter(|item| {
            item.connected_account_id
                .as_deref()
                .is_some_and(|id| account_ids.contains(id))
        })
        .collect();
    Ok((mine, account_ids))
}

#[async_trait]
impl Tool for ListAppTriggersTool {
    fn name(&self) -> &str {
        LIST
    }

    fn description(&self) -> &str {
        "List active Composio app triggers (webhooks) on the user's connected apps. Pass `app` \
         (a lowercase toolkit slug such as `github`, `linear`, `gmail`, `slack`, `stripe`) to \
         also list available trigger types and their required `config_schema` for that app."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "app": {
                    "type": "string",
                    "description": "Optional lowercase app slug (e.g. github, linear, gmail, slack) to list available trigger types and config schemas for."
                },
                "include_disabled": {
                    "type": "boolean",
                    "description": "Include disabled trigger instances in the active list."
                }
            },
            "additionalProperties": false
        })
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("app").and_then(Value::as_str) {
            Some(app) if !app.trim().is_empty() => format!("Checking {} triggers", app.trim()),
            _ => "Listing app triggers".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        let args: ListArgs = ctx.parse_args(LIST)?;
        let app_filter = match args.app.as_deref().map(|s| s.trim().to_ascii_lowercase()) {
            Some(slug) if !slug.is_empty() => {
                if !valid_slug(&slug) {
                    return Ok(ToolResult::failure(
                        id,
                        format!(
                            "Invalid app slug {:?}. Use a lowercase slug like github or linear.",
                            slug
                        ),
                    ));
                }
                Some(slug)
            }
            _ => None,
        };

        let Some(client) = self.user.composio_client().await else {
            return Ok(ToolResult::failure(id, NOT_CONFIGURED));
        };

        let mut sections = Vec::new();

        match user_triggers(&client, &self.user, args.include_disabled).await {
            Ok((instances, _)) => {
                if instances.is_empty() {
                    sections.push("Active triggers: none.".to_owned());
                } else {
                    let body = instances
                        .iter()
                        .map(format_instance)
                        .collect::<Vec<_>>()
                        .join("\n");
                    sections.push(format!("Active triggers ({}):\n{body}", instances.len()));
                }
            }
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Unable to list active triggers: {error:#}"),
                ));
            }
        }

        if let Some(app) = app_filter {
            match client
                .list_trigger_types(std::slice::from_ref(&app), None)
                .await
            {
                Ok(page) => {
                    if page.items.is_empty() {
                        sections.push(format!("Available triggers for {app}: none."));
                    } else {
                        let shown: Vec<String> = page
                            .items
                            .iter()
                            .take(MAX_TRIGGER_TYPES)
                            .map(format_trigger_type)
                            .collect();
                        let extra = if page.items.len() > MAX_TRIGGER_TYPES {
                            format!(
                                "\n(Showing {MAX_TRIGGER_TYPES} of {} trigger types.)",
                                page.items.len()
                            )
                        } else {
                            String::new()
                        };
                        sections.push(format!(
                            "Available triggers for {app}:\n{}{extra}",
                            shown.join("\n")
                        ));
                    }
                }
                Err(error) => {
                    return Ok(ToolResult::failure(
                        id,
                        format!("Unable to list trigger types for {app}: {error:#}"),
                    ));
                }
            }
        }

        Ok(ToolResult::success(id, sections.join("\n\n")))
    }
}

#[async_trait]
impl Tool for CreateAppTriggerTool {
    fn name(&self) -> &str {
        CREATE
    }

    fn description(&self) -> &str {
        "Create and enable a Composio trigger on one of the user's connected apps. Call \
         `list_app_triggers` with `app` first to get the exact `trigger_slug` and required \
         `config` schema. Requires user approval."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "app": {
                    "type": "string",
                    "description": "Lowercase app slug (e.g. github, linear, gmail, slack)."
                },
                "trigger_slug": {
                    "type": "string",
                    "description": "Exact Composio trigger slug from list_app_triggers (e.g. GITHUB_COMMIT_EVENT)."
                },
                "connected_account_id": {
                    "type": "string",
                    "description": "Optional connected account ID if the user has multiple accounts for this app."
                },
                "config": {
                    "type": "object",
                    "description": "Trigger configuration object matching the trigger's config_schema."
                }
            },
            "required": ["app", "trigger_slug"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("trigger_slug").and_then(Value::as_str) {
            Some(slug) if !slug.trim().is_empty() => format!("Creating trigger {}", slug.trim()),
            _ => "Creating an app trigger".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: CreateArgs = ctx.parse_args(CREATE)?;
        let app = args.app.trim().to_ascii_lowercase();
        if !valid_slug(&app) {
            return Ok(ToolResult::failure(
                id,
                format!("Not created: invalid app slug {:?}.", args.app),
            ));
        }

        let trigger_slug = args.trigger_slug.trim().to_owned();
        if !valid_trigger_slug(&trigger_slug) {
            return Ok(ToolResult::failure(
                id,
                format!("Not created: invalid trigger_slug {:?}.", args.trigger_slug),
            ));
        }

        let Some(client) = self.user.composio_client().await else {
            return Ok(ToolResult::failure(id, NOT_CONFIGURED));
        };

        let accounts = match connected_accounts(&client, self.user.external_id()).await {
            Ok(list) => list,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Not created: unable to list connected accounts: {error:#}"),
                ));
            }
        };
        let matching: Vec<_> = accounts
            .iter()
            .filter(|account| account.toolkit_slug() == Some(app.as_str()))
            .collect();

        if matching.is_empty() {
            return Ok(ToolResult::failure(
                id,
                format!(
                    "Not created: {app} is not connected. Call connect_app with slug {:?} first.",
                    app
                ),
            ));
        }

        let account_id = match args
            .connected_account_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(requested) => {
                if !matching.iter().any(|account| account.id == requested) {
                    let ids = matching
                        .iter()
                        .map(|a| a.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Ok(ToolResult::failure(
                        id,
                        format!(
                            "Not created: connected_account_id {:?} does not match an active {app} account ({ids}).",
                            requested
                        ),
                    ));
                }
                requested.to_owned()
            }
            None if matching.len() == 1 => matching[0].id.clone(),
            None => {
                let ids = matching
                    .iter()
                    .map(|a| a.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                return Ok(ToolResult::failure(
                    id,
                    format!(
                        "Not created: multiple {app} accounts are connected ({ids}). Pass connected_account_id."
                    ),
                ));
            }
        };

        let trigger_type = match client.get_trigger_type(&trigger_slug).await {
            Ok(tt) => tt,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!(
                        "Not created: trigger {:?} was not found or could not be checked ({error:#}). Call list_app_triggers with app={:?}.",
                        trigger_slug, app
                    ),
                ));
            }
        };

        let config = Value::Object(args.config.unwrap_or_default());

        if self.approved.as_deref() != Some(id) {
            let mut fields = vec![
                approval_field("App", app.clone()),
                approval_field(
                    "Trigger",
                    trigger_type
                        .display_name
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .map_or_else(
                            || trigger_slug.clone(),
                            |name| format!("{name} ({trigger_slug})"),
                        ),
                ),
                approval_field("Account", account_id.clone()),
            ];

            if let Some(obj) = config.as_object()
                && !obj.is_empty()
            {
                fields.push(approval_field(
                    "Config",
                    permissions::shown_text(&compact_json(&config, 300)),
                ));
            }

            let approval = Approval {
                app: APP_NAME.to_owned(),
                action: CREATE_ACTION.to_owned(),
                fields,
                arguments: String::new(),
            };
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload { approval }),
            ));
        }

        let created = match client
            .create_trigger(&trigger_slug, &account_id, config)
            .await
        {
            Ok(made) => made,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Not created: Composio rejected the trigger: {error:#}"),
                ));
            }
        };

        if let Err(error) = client.enable_trigger(&created.trigger_id).await {
            log::warn!(
                "app_triggers: created {} but enable_trigger failed: {error:#}; user={}",
                created.trigger_id,
                self.user
            );
        }

        Ok(ToolResult::success(
            id,
            format!(
                "Created and enabled trigger {trigger_slug} on {app} (trigger_id: {}, account: {account_id}).\n\
                 Deliveries go to your Composio project's configured Webhook URL (point it at a Thingy inbound webhook from create_webhook if not already set).",
                created.trigger_id
            ),
        ))
    }
}

#[async_trait]
impl Tool for DeleteAppTriggerTool {
    fn name(&self) -> &str {
        DELETE
    }

    fn description(&self) -> &str {
        "Delete an existing Composio app trigger by `trigger_id` (from `list_app_triggers`). \
         Requires user approval."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "trigger_id": {
                    "type": "string",
                    "description": "The trigger instance ID to delete (e.g. ti_abc123)."
                }
            },
            "required": ["trigger_id"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Deleting an app trigger".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: DeleteArgs = ctx.parse_args(DELETE)?;
        let trigger_id = args.trigger_id.trim();
        if trigger_id.is_empty() || trigger_id.len() > MAX_SLUG_LEN {
            return Ok(ToolResult::failure(
                id,
                "Not deleted: trigger_id is empty or too long.",
            ));
        }

        let Some(client) = self.user.composio_client().await else {
            return Ok(ToolResult::failure(id, NOT_CONFIGURED));
        };

        let (instances, _) = match user_triggers(&client, &self.user, true).await {
            Ok(res) => res,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Not deleted: unable to inspect active triggers: {error:#}"),
                ));
            }
        };
        let Some(existing) = instances.iter().find(|item| item.id == trigger_id) else {
            return Ok(ToolResult::failure(
                id,
                format!(
                    "Not deleted: no trigger {trigger_id:?} belongs to your connected accounts."
                ),
            ));
        };

        if self.approved.as_deref() != Some(id) {
            let approval = Approval {
                app: APP_NAME.to_owned(),
                action: DELETE_ACTION.to_owned(),
                fields: vec![
                    approval_field("Trigger ID", trigger_id),
                    approval_field(
                        "Trigger",
                        existing.trigger_name.as_deref().unwrap_or("unknown"),
                    ),
                    approval_field(
                        "Account",
                        existing
                            .connected_account_id
                            .as_deref()
                            .unwrap_or("unknown"),
                    ),
                ],
                arguments: String::new(),
            };
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload { approval }),
            ));
        }

        if let Err(error) = client.delete_trigger(trigger_id).await {
            return Ok(ToolResult::failure(
                id,
                format!("Not deleted: Composio returned an error: {error:#}"),
            ));
        }

        Ok(ToolResult::success(
            id,
            format!(
                "Deleted trigger {} ({trigger_id}).",
                existing.trigger_name.as_deref().unwrap_or("trigger")
            ),
        ))
    }
}

#[cfg(test)]
#[path = "../tests/tools_app_triggers.rs"]
mod tests;
