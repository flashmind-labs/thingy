//! Agents can list inbound webhooks freely. Creating, updating and deleting
//! webhooks require user approval each time and are unavailable on turns from
//! untrusted text. Approval cards omit secret values.

use crate::{
    account::user::User,
    api::webhooks::webhook_url,
    app::App,
    apps::permissions::{self, ApprovalPayload, Approved},
    protocol::{
        Approval, ApprovalField, WebhookPost,
        http::{SERVER_PATH, ServerInfo, decode as decode_msgpack},
    },
    store::{NewWebhook, UpdateWebhook, WebhookRow},
};
use anyhow::Result;
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use url::Url;
use uuid::Uuid;

pub(crate) const LIST: &str = "webhook_list";
pub(crate) const CREATE: &str = "webhook_create";
pub(crate) const UPDATE: &str = "webhook_update";
pub(crate) const DELETE: &str = "webhook_delete";
pub(crate) const SET_PUBLIC_URL: &str = "webhook_set_public_url";
pub(crate) const VERIFY_PUBLIC_URL: &str = "webhook_verify_public_url";

const APP_NAME: &str = "Webhooks";
const CREATE_ACTION: &str = "create a webhook";
const UPDATE_ACTION: &str = "update a webhook";
const DELETE_ACTION: &str = "delete a webhook";
const SET_PUBLIC_URL_ACTION: &str = "set the server public URL";
const VERIFY_TIMEOUT: Duration = Duration::from_secs(10);

const MAX_NAME_LEN: usize = 120;
const MAX_PROMPT_LEN: usize = 2000;
const MAX_SECRET_LEN: usize = 512;

const UNTRUSTED: &str = "Not done: this turn started from untrusted external text, so it cannot \
    create, update or delete webhooks. Tell the user they can ask for it themselves.";

pub(crate) struct ListWebhooksTool {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
}

pub(crate) struct CreateWebhookTool {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
    pub(crate) approved: Approved,
    pub(crate) untrusted: bool,
}

pub(crate) struct UpdateWebhookTool {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
    pub(crate) approved: Approved,
    pub(crate) untrusted: bool,
}

pub(crate) struct DeleteWebhookTool {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
    pub(crate) approved: Approved,
    pub(crate) untrusted: bool,
}

pub(crate) struct SetPublicUrlTool {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
    pub(crate) approved: Approved,
    pub(crate) untrusted: bool,
}

pub(crate) struct VerifyPublicUrlTool {
    pub(crate) app: Arc<App>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetPublicUrlArgs {
    url: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyPublicUrlArgs {
    url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateArgs {
    name: String,
    #[serde(default)]
    custom_domain: Option<String>,
    #[serde(default)]
    secret: Option<String>,
    #[serde(default)]
    generate_secret: bool,
    #[serde(default)]
    prompt: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateArgs {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    custom_domain: Option<Option<String>>,
    #[serde(default)]
    secret: Option<Option<String>>,
    #[serde(default)]
    prompt: Option<Option<String>>,
    #[serde(default)]
    enabled: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteArgs {
    id: String,
}

/// Validates a custom domain / base URL (`http://` or `https://` with a host).
pub(crate) fn validate_custom_domain(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("custom_domain cannot be empty.".to_owned());
    }

    let parsed = Url::parse(trimmed)
        .map_err(|_| "custom_domain must be a full http:// or https:// URL.".to_owned())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("custom_domain must use http:// or https://.".to_owned());
    }
    if parsed.host_str().is_none() {
        return Err("custom_domain must include a hostname.".to_owned());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("custom_domain must not include a query string or fragment.".to_owned());
    }

    Ok(trimmed.trim_end_matches('/').to_owned())
}

fn validate_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("name cannot be empty.".to_owned());
    }
    if trimmed.chars().count() > MAX_NAME_LEN {
        return Err(format!("name must be at most {MAX_NAME_LEN} characters."));
    }
    Ok(trimmed.to_owned())
}

fn validate_optional_text(raw: &str, field: &str, max_len: usize) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} cannot be empty."));
    }
    if trimmed.chars().count() > max_len {
        return Err(format!("{field} must be at most {max_len} characters."));
    }
    Ok(trimmed.to_owned())
}

fn approval_field(label: &str, value: impl Into<String>) -> ApprovalField {
    ApprovalField {
        label: label.to_owned(),
        value: value.into(),
        item: None,
        email: None,
    }
}

fn format_webhook(row: &WebhookRow, public_url: Option<&str>) -> String {
    let url = webhook_url(public_url, row.custom_domain.as_deref(), &row.token);
    let status = if row.enabled { "enabled" } else { "disabled" };
    let auth = if row.secret.is_some() {
        "secret configured"
    } else {
        "no secret"
    };
    let mut lines = vec![format!(
        "- {} (id: {}, {}, {}): {}",
        row.name, row.id, status, auth, url
    )];
    if let Some(domain) = &row.custom_domain {
        lines.push(format!("  custom domain: {domain}"));
    }
    match row.post {
        Some(WebhookPost::NewChat) => {
            lines.push("  posts each call to a new chat, with no model".into())
        }
        Some(_) => lines.push("  posts each call to one chat, with no model".into()),
        None => {}
    }
    if let Some(prompt) = &row.prompt {
        lines.push(format!("  instructions: {prompt}"));
    }
    if let Some(triggered) = row.last_triggered_at {
        lines.push(format!("  last triggered: {}", triggered.to_rfc3339()));
    }
    lines.join("\n")
}

#[async_trait]
impl Tool for ListWebhooksTool {
    fn name(&self) -> &str {
        LIST
    }

    fn description(&self) -> &str {
        "List the user's configured inbound webhooks, including each webhook's id, name, URL, \
         custom domain, status, and instructions, plus the server's public URL, local HTTP \
         listen address, and server ID."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Listing webhooks".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        let webhooks = match self.app.store.list_webhooks(self.user.id()).await {
            Ok(rows) => rows,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Unable to list webhooks: {error}"),
                ));
            }
        };

        let public_url = self.app.public_url();
        let mut meta = vec![match public_url.as_deref() {
            Some(url) => format!("Server public URL: {url}"),
            None if self.user.is_member() => "Server public URL: not configured (only the server's admin can set it; pass custom_domain on a webhook).".to_owned(),
            None => "Server public URL: not configured (use webhook_set_public_url or pass custom_domain on a webhook).".to_owned(),
        }];
        if let Some(listen) = self.app.http_listen() {
            meta.push(format!("Local HTTP origin: http://{listen}"));
        }
        if let Some(server_id) = self.app.server_id() {
            meta.push(format!("Server ID: {server_id}"));
        }
        let header = meta.join("\n");

        if webhooks.is_empty() {
            return Ok(ToolResult::success(
                id,
                format!("{header}\nNo webhooks configured."),
            ));
        }

        let body = webhooks
            .iter()
            .map(|row| format_webhook(row, public_url.as_deref()))
            .collect::<Vec<_>>()
            .join("\n");

        Ok(ToolResult::success(id, format!("{header}\n\n{body}")))
    }
}

#[async_trait]
impl Tool for CreateWebhookTool {
    fn name(&self) -> &str {
        CREATE
    }

    fn description(&self) -> &str {
        "Create an inbound webhook URL that external services can POST to. Deliveries arrive as \
         account events and wake Thingy as notifications when they need the user. Optionally set \
         a custom_domain (such as https://hooks.example.com), a signing secret (or set \
         generate_secret: true), and instructions (prompt) for how to handle deliveries. \
         Requires user approval."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": MAX_NAME_LEN,
                    "description": "A short name for this webhook, such as Stripe Billing or GitHub Deploy."
                },
                "custom_domain": {
                    "type": "string",
                    "description": "Optional custom base URL (http:// or https://), overriding the server's public_url."
                },
                "secret": {
                    "type": "string",
                    "maxLength": MAX_SECRET_LEN,
                    "description": "Optional shared secret used to verify X-Hub-Signature-256, X-Webhook-Signature, X-Webhook-Secret, or Authorization: Bearer."
                },
                "generate_secret": {
                    "type": "boolean",
                    "description": "Generate a random secret automatically when true and no secret is provided."
                },
                "prompt": {
                    "type": "string",
                    "maxLength": MAX_PROMPT_LEN,
                    "description": "Optional instructions describing how to handle incoming deliveries."
                }
            },
            "required": ["name"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("name").and_then(Value::as_str) {
            Some(name) => format!("Creating webhook {name}"),
            None => "Creating a webhook".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: CreateArgs = match ctx.parse_args(CREATE) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };

        let name = match validate_name(&args.name) {
            Ok(name) => name,
            Err(reason) => return Ok(ToolResult::failure(id, format!("Not created: {reason}"))),
        };
        let custom_domain = match args.custom_domain.as_deref() {
            Some(raw) => match validate_custom_domain(raw) {
                Ok(domain) => Some(domain),
                Err(reason) => {
                    return Ok(ToolResult::failure(id, format!("Not created: {reason}")));
                }
            },
            None => None,
        };
        let prompt = match args.prompt.as_deref() {
            Some(raw) => match validate_optional_text(raw, "prompt", MAX_PROMPT_LEN) {
                Ok(text) => Some(text),
                Err(reason) => {
                    return Ok(ToolResult::failure(id, format!("Not created: {reason}")));
                }
            },
            None => None,
        };
        let secret = match args.secret.as_deref() {
            Some(raw) => match validate_optional_text(raw, "secret", MAX_SECRET_LEN) {
                Ok(text) => Some(text),
                Err(reason) => {
                    return Ok(ToolResult::failure(id, format!("Not created: {reason}")));
                }
            },
            None if args.generate_secret => Some(format!("whsec_{}", Uuid::new_v4().simple())),
            None => None,
        };
        let current_public_url = self.app.public_url();
        if self.approved.take(self.name(), id, &ctx.args).is_none() {
            let mut fields = vec![approval_field("Name", name.clone())];
            if let Some(domain) = &custom_domain {
                fields.push(approval_field(
                    "Custom domain",
                    permissions::shown_text(domain),
                ));
            } else if let Some(public_url) = current_public_url.as_deref() {
                fields.push(approval_field(
                    "Domain",
                    permissions::shown_text(public_url),
                ));
            }
            if secret.is_some() {
                fields.push(approval_field(
                    "Secret",
                    if args.generate_secret && args.secret.is_none() {
                        "generated automatically"
                    } else {
                        "configured"
                    },
                ));
            }
            if let Some(prompt) = &prompt {
                fields.push(approval_field(
                    "Instructions",
                    permissions::shown_text(prompt),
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

        let created = match self
            .app
            .store
            .create_webhook(
                self.user.id(),
                NewWebhook {
                    name: &name,
                    secret: secret.as_deref(),
                    custom_domain: custom_domain.as_deref(),
                    prompt: prompt.as_deref(),
                    bot_id: None,
                    post: None,
                    chat_id: None,
                },
            )
            .await
        {
            Ok(row) => row,
            Err(error) => {
                return Ok(ToolResult::failure(id, format!("Not created: {error}")));
            }
        };

        let url = webhook_url(
            current_public_url.as_deref(),
            created.custom_domain.as_deref(),
            &created.token,
        );
        let mut response = format!(
            "Created webhook {} (id: {}).\nURL: {url}",
            created.name, created.id
        );
        if args.generate_secret
            && args.secret.is_none()
            && let Some(generated) = &created.secret
        {
            response.push_str(&format!("\nGenerated secret: {generated}"));
        }
        if current_public_url.is_none() && created.custom_domain.is_none() {
            response.push_str(
                "\nNote: server public_url is not configured yet, so this is a relative path.",
            );
        }

        Ok(ToolResult::success(id, response))
    }
}

#[async_trait]
impl Tool for UpdateWebhookTool {
    fn name(&self) -> &str {
        UPDATE
    }

    fn description(&self) -> &str {
        "Update an existing inbound webhook's name, custom_domain, secret, instructions (prompt), \
         or enabled status. Pass null for an optional field to clear it. Requires user approval."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": {
                    "type": "string",
                    "description": "The webhook id from webhook_list."
                },
                "name": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": MAX_NAME_LEN,
                    "description": "New name for the webhook."
                },
                "custom_domain": {
                    "type": ["string", "null"],
                    "description": "Custom base URL (http:// or https://), or null to use the server default."
                },
                "secret": {
                    "type": ["string", "null"],
                    "maxLength": MAX_SECRET_LEN,
                    "description": "New shared secret, or null to disable secret verification."
                },
                "prompt": {
                    "type": ["string", "null"],
                    "maxLength": MAX_PROMPT_LEN,
                    "description": "New instructions, or null to clear."
                },
                "enabled": {
                    "type": "boolean",
                    "description": "Whether the webhook accepts deliveries."
                }
            },
            "required": ["id"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Updating a webhook".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: UpdateArgs = match ctx.parse_args(UPDATE) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };

        let existing = match self
            .app
            .store
            .get_webhook(self.user.id(), args.id.trim())
            .await
        {
            Ok(Some(row)) => row,
            Ok(None) => {
                return Ok(ToolResult::failure(
                    id,
                    "No webhook has that id. Call webhook_list for the ids.",
                ));
            }
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Unable to load webhook: {error}"),
                ));
            }
        };

        let name = match args.name.as_deref() {
            Some(raw) => match validate_name(raw) {
                Ok(value) => Some(value),
                Err(reason) => {
                    return Ok(ToolResult::failure(id, format!("Not updated: {reason}")));
                }
            },
            None => None,
        };
        let custom_domain = match args.custom_domain {
            Some(Some(raw)) => match validate_custom_domain(&raw) {
                Ok(value) => Some(Some(value)),
                Err(reason) => {
                    return Ok(ToolResult::failure(id, format!("Not updated: {reason}")));
                }
            },
            Some(None) => Some(None),
            None => None,
        };
        let secret = match args.secret {
            Some(Some(raw)) => match validate_optional_text(&raw, "secret", MAX_SECRET_LEN) {
                Ok(value) => Some(Some(value)),
                Err(reason) => {
                    return Ok(ToolResult::failure(id, format!("Not updated: {reason}")));
                }
            },
            Some(None) => Some(None),
            None => None,
        };
        let prompt = match args.prompt {
            Some(Some(raw)) => match validate_optional_text(&raw, "prompt", MAX_PROMPT_LEN) {
                Ok(value) => Some(Some(value)),
                Err(reason) => {
                    return Ok(ToolResult::failure(id, format!("Not updated: {reason}")));
                }
            },
            Some(None) => Some(None),
            None => None,
        };
        if existing.post.is_some() && matches!(prompt, Some(Some(_))) {
            return Ok(ToolResult::failure(
                id,
                "Not updated: this webhook posts calls to a chat and takes no instructions. The \
                 user can change that in Settings > Webhooks.",
            ));
        }

        if self.approved.take(self.name(), id, &ctx.args).is_none() {
            let mut fields = vec![approval_field(
                "Webhook",
                name.as_deref().unwrap_or(&existing.name),
            )];
            if let Some(prompt) = &prompt {
                fields.push(approval_field(
                    "Instructions",
                    prompt
                        .as_deref()
                        .map(permissions::shown_text)
                        .unwrap_or_else(|| "removed".to_owned()),
                ));
            }
            if let Some(enabled) = args.enabled {
                fields.push(approval_field(
                    "Status",
                    if enabled { "enabled" } else { "disabled" },
                ));
            }
            if let Some(domain) = &custom_domain {
                fields.push(approval_field(
                    "Custom domain",
                    domain
                        .as_deref()
                        .map(permissions::shown_text)
                        .unwrap_or_else(|| "server default".to_owned()),
                ));
            }
            if let Some(secret_change) = &secret {
                fields.push(approval_field(
                    "Secret",
                    if secret_change.is_some() {
                        "updated"
                    } else {
                        "removed"
                    },
                ));
            }
            let approval = Approval {
                app: APP_NAME.to_owned(),
                action: UPDATE_ACTION.to_owned(),
                fields,
                arguments: String::new(),
            };
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload { approval }),
            ));
        }

        let updated = match self
            .app
            .store
            .update_webhook(
                self.user.id(),
                &existing.id,
                UpdateWebhook {
                    name: name.as_deref(),
                    secret: secret.as_ref().map(|opt| opt.as_deref()),
                    custom_domain: custom_domain.as_ref().map(|opt| opt.as_deref()),
                    prompt: prompt.as_ref().map(|opt| opt.as_deref()),
                    bot_id: None,
                    post: None,
                    enabled: args.enabled,
                },
            )
            .await
        {
            Ok(Some(row)) => row,
            Ok(None) => {
                return Ok(ToolResult::failure(
                    id,
                    "Webhook was removed before it could be updated.",
                ));
            }
            Err(error) => return Ok(ToolResult::failure(id, format!("Not updated: {error}"))),
        };

        let public_url = self.app.public_url();
        Ok(ToolResult::success(
            id,
            format!(
                "Updated webhook:\n{}",
                format_webhook(&updated, public_url.as_deref())
            ),
        ))
    }
}

#[async_trait]
impl Tool for DeleteWebhookTool {
    fn name(&self) -> &str {
        DELETE
    }

    fn description(&self) -> &str {
        "Delete an inbound webhook by id so it stops accepting deliveries. Requires user approval."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": {
                    "type": "string",
                    "description": "The webhook id from webhook_list."
                }
            },
            "required": ["id"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Deleting a webhook".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: DeleteArgs = match ctx.parse_args(DELETE) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };

        let existing = match self
            .app
            .store
            .get_webhook(self.user.id(), args.id.trim())
            .await
        {
            Ok(Some(row)) => row,
            Ok(None) => {
                return Ok(ToolResult::failure(
                    id,
                    "No webhook has that id. Call webhook_list for the ids.",
                ));
            }
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Unable to load webhook: {error}"),
                ));
            }
        };

        if self.approved.take(self.name(), id, &ctx.args).is_none() {
            let public_url = self.app.public_url();
            let url = webhook_url(
                public_url.as_deref(),
                existing.custom_domain.as_deref(),
                &existing.token,
            );
            let approval = Approval {
                app: APP_NAME.to_owned(),
                action: DELETE_ACTION.to_owned(),
                fields: vec![
                    approval_field("Name", existing.name.clone()),
                    approval_field("URL", permissions::shown_text(&url)),
                ],
                arguments: String::new(),
            };
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload { approval }),
            ));
        }

        match self
            .app
            .store
            .delete_webhook(self.user.id(), &existing.id)
            .await
        {
            Ok(true) => Ok(ToolResult::success(
                id,
                format!("Deleted webhook {}.", existing.name),
            )),
            Ok(false) => Ok(ToolResult::failure(id, "Webhook was already deleted.")),
            Err(error) => Ok(ToolResult::failure(id, format!("Not deleted: {error}"))),
        }
    }
}

#[async_trait]
impl Tool for SetPublicUrlTool {
    fn name(&self) -> &str {
        SET_PUBLIC_URL
    }

    fn description(&self) -> &str {
        "Set or clear the server's public base URL / custom domain (such as \
         https://hooks.example.com) used for inbound webhooks and share links. Pass null to clear it. \
         Persists across restarts and takes effect immediately. Call webhook_verify_public_url first \
         to confirm the domain reaches this server. Requires user approval."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "url": {
                    "type": ["string", "null"],
                    "description": "Full http:// or https:// base URL pointing at this server, or null to clear."
                }
            },
            "required": ["url"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("url").and_then(Value::as_str) {
            Some(url) => format!("Setting server public URL to {url}"),
            None => "Clearing server public URL".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        if self.untrusted {
            return Ok(ToolResult::failure(id, UNTRUSTED));
        }

        let args: SetPublicUrlArgs = match ctx.parse_args(SET_PUBLIC_URL) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };

        let validated = match args.url.as_deref() {
            Some(raw) => match validate_custom_domain(raw) {
                Ok(url) => Some(url),
                Err(reason) => return Ok(ToolResult::failure(id, format!("Not saved: {reason}"))),
            },
            None => None,
        };

        if self.approved.take(self.name(), id, &ctx.args).is_none() {
            let value = validated
                .as_deref()
                .map(permissions::shown_text)
                .unwrap_or_else(|| "clear (none)".to_owned());
            let approval = Approval {
                app: APP_NAME.to_owned(),
                action: SET_PUBLIC_URL_ACTION.to_owned(),
                fields: vec![approval_field("Public URL", value)],
                arguments: String::new(),
            };
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload { approval }),
            ));
        }

        if let Err(error) = self.app.check_public_url_free().await {
            return Ok(ToolResult::failure(id, format!("Not saved: {error}")));
        }

        if let Err(error) = self
            .app
            .set_public_url(validated.clone(), self.user.id())
            .await
        {
            return Ok(ToolResult::failure(id, format!("Not saved: {error}")));
        }

        Ok(match validated {
            Some(url) => ToolResult::success(id, format!("Server public URL set to {url}.")),
            None => ToolResult::success(id, "Server public URL cleared."),
        })
    }
}

#[async_trait]
impl Tool for VerifyPublicUrlTool {
    fn name(&self) -> &str {
        VERIFY_PUBLIC_URL
    }

    fn description(&self) -> &str {
        "Verify that a public URL or custom domain routes to this thingy-server instance by \
         requesting GET <url>/server and matching the server ID."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "description": "The http:// or https:// base URL to verify."
                }
            },
            "required": ["url"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("url").and_then(Value::as_str) {
            Some(url) => format!("Verifying public URL {url}"),
            None => "Verifying public URL".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let id = ctx.tool_call_id;
        let args: VerifyPublicUrlArgs = match ctx.parse_args(VERIFY_PUBLIC_URL) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };

        let base = match validate_custom_domain(&args.url) {
            Ok(url) => url,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        let target = format!("{base}{SERVER_PATH}");
        let client = match reqwest::Client::builder().timeout(VERIFY_TIMEOUT).build() {
            Ok(client) => client,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Could not build HTTP client: {error}"),
                ));
            }
        };

        let response = match client.get(&target).send().await {
            Ok(resp) => resp,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Could not reach {target}: {error}"),
                ));
            }
        };

        let status = response.status();
        let body = match response.bytes().await {
            Ok(bytes) => bytes,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Reached {target} ({status}) but failed to read response: {error}"),
                ));
            }
        };

        if !status.is_success() {
            return Ok(ToolResult::failure(
                id,
                format!("{target} responded with HTTP {status}, expected 200 OK."),
            ));
        }

        let info: ServerInfo = match decode_msgpack(&body) {
            Ok(info) => info,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!(
                        "{target} returned HTTP 200 but not a valid thingy-server response ({error})."
                    ),
                ));
            }
        };

        if let Some(expected) = self.app.server_id() {
            let expected_str = expected.to_string();
            if info.id != expected_str {
                return Ok(ToolResult::failure(
                    id,
                    format!(
                        "{target} reached a different thingy-server (got id {}, expected {}).",
                        info.id, expected_str
                    ),
                ));
            }
        }

        Ok(ToolResult::success(
            id,
            format!(
                "Verified: {base} routes to this thingy-server (id: {}).",
                info.id
            ),
        ))
    }
}
