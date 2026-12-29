//! The agent's listener tools. Listing is free. Creating, changing and deleting one ask the user
//! each time and are unavailable on turns from untrusted text.

use super::{Rules, Source};
use crate::{
    account::user::User,
    app::App,
    apps::permissions::{ApprovalPayload, Approved, shown_text},
    protocol::{Approval, ApprovalField},
    routines::events::Topic,
    store::{ListenerRow, NewListener, UpdateListener},
    vault::HostPattern,
};
use anyhow::Result;
use async_trait::async_trait;
use flashmind::{
    cron::CronJob,
    types::tool::{Tool, ToolContext, ToolResult},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fmt::Write, sync::Arc};
use uuid::Uuid;

const LIST: &str = "listener_list";
const CREATE: &str = "listener_create";
const UPDATE: &str = "listener_update";
const DELETE: &str = "listener_delete";

const APP_NAME: &str = "Listeners";
const MAX_NAME: usize = 120;
const MAX_FIELDS: usize = 20;

const UNTRUSTED: &str = "Not done: this turn started from untrusted external text, so it cannot \
    create, change or delete listeners. Tell the user they can ask for it themselves.";
const UNKNOWN: &str = "No listener has that id. Call listener_list for the ids.";

pub(crate) struct ListListenersTool {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
}

pub(crate) struct CreateListenerTool {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
    pub(crate) approved: Approved,
    pub(crate) untrusted: bool,
}

pub(crate) struct UpdateListenerTool {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
    pub(crate) approved: Approved,
    pub(crate) untrusted: bool,
}

pub(crate) struct DeleteListenerTool {
    pub(crate) app: Arc<App>,
    pub(crate) user: Arc<User>,
    pub(crate) approved: Approved,
    pub(crate) untrusted: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateArgs {
    name: String,
    routine: Uuid,
    source: Source,
    #[serde(default)]
    rules: Rules,
    #[serde(default)]
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateArgs {
    id: Uuid,
    name: Option<String>,
    routine: Option<Uuid>,
    enabled: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteArgs {
    id: Uuid,
}

/// The name without the spaces around it, or why it is refused.
fn name_of(name: &str) -> Result<&str, String> {
    let name = name.trim();

    match !name.is_empty() && name.chars().count() <= MAX_NAME {
        true => Ok(name),
        false => Err(format!("name must be 1 to {MAX_NAME} characters.")),
    }
}

/// The user's event routine `id` for what listeners hear, or why it cannot be one's.
async fn routine_of(user: &User, id: Uuid) -> Result<CronJob, String> {
    user.event_routines()
        .await
        .map_err(|error| format!("unable to read the routines: {error}"))?
        .into_iter()
        .find(|routine| routine.job.id == id && routine.topic == Topic::Listeners)
        .map(|routine| routine.job)
        .ok_or_else(|| {
            "routine is not an event routine that is on with the topic listeners. Make one with \
             event_routine first."
                .to_owned()
        })
}

fn label(job: &CronJob) -> String {
    let label = job.metadata.get("label").and_then(Value::as_str);
    shown_text(label.unwrap_or_default())
}

/// Checks that each secret of `source` is saved and allowed for every host that gets it.
async fn check_secrets(user: &User, source: &Source) -> Result<(), String> {
    let saved = user
        .saved_secrets()
        .await
        .map_err(|error| format!("unable to read the secrets: {error}"))?;
    let hosts = source.hosts();

    for name in source.secrets() {
        let Some(secret) = saved.iter().find(|secret| secret.name == name.as_ref()) else {
            return Err(format!(
                "there is no secret named {name}. The user adds it in Settings > Secrets, \
                 allowed for {}.",
                hosts.join(" and ")
            ));
        };
        let patterns: Vec<HostPattern> = secret
            .hosts
            .iter()
            .filter_map(|host| host.parse().ok())
            .collect();
        let missing: Vec<&str> = hosts
            .iter()
            .copied()
            .filter(|host| !patterns.iter().any(|pattern| pattern.matches(host)))
            .collect();

        if !missing.is_empty() {
            return Err(format!(
                "the secret {name} is not allowed for {}. Only the user can allow it there, in \
                 Settings > Secrets.",
                missing.join(" and ")
            ));
        }
    }

    Ok(())
}

fn check_rules(source: &Source, rules: &Rules) -> Result<(), String> {
    if matches!(source, Source::Tractive(_)) && *rules != Rules::default() {
        return Err("a tractive source takes signals, not rules.".to_owned());
    }

    let on_change = rules
        .on_change
        .as_ref()
        .map_or(0, |change| change.fields.len());
    let most = rules.filter.len().max(rules.include.len()).max(on_change);

    if most > MAX_FIELDS {
        return Err(format!("a rule takes at most {MAX_FIELDS} fields."));
    }

    if rules.on_change.is_some() && on_change == 0 {
        return Err("on_change needs at least one field.".to_owned());
    }

    if !rules.filter.iter().all(|condition| condition.makes_sense()) {
        return Err("contains takes text, and at_least and at_most take a number.".to_owned());
    }

    Ok(())
}

fn field(label: &str, value: impl Into<String>) -> ApprovalField {
    ApprovalField {
        label: label.to_owned(),
        value: value.into(),
        item: None,
        email: None,
    }
}

/// What a source connects to and signs in with, for the card.
fn source_fields(source: &Source) -> Vec<ApprovalField> {
    let mut fields = vec![field("Connects to", source.to_string())];
    let secrets: Vec<&str> = source
        .secrets()
        .into_iter()
        .map(|name| name.as_ref())
        .collect();

    if !secrets.is_empty() {
        fields.push(field("Uses the secrets", secrets.join(", ")));
    }

    fields
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

fn ask(call: &str, action: &str, fields: Vec<ApprovalField>) -> ToolResult {
    ToolResult::interrupt(
        call,
        Arc::new(ApprovalPayload {
            approval: Approval {
                app: APP_NAME.to_owned(),
                action: action.to_owned(),
                fields,
                arguments: String::new(),
            },
        }),
    )
}

/// How `row` is doing, with its routine on or not.
fn standing(app: &App, row: &ListenerRow, routine_on: bool) -> String {
    match (row.enabled, app.listeners.status(row.id)) {
        (false, _) => "off".to_owned(),
        (true, _) if !routine_on => "on, but closed: its routine is off or deleted".to_owned(),
        (true, Some(status)) => format!("on, {status}"),
        (true, None) => "on, about to connect".to_owned(),
    }
}

#[async_trait]
impl Tool for ListListenersTool {
    fn name(&self) -> &str {
        LIST
    }

    fn description(&self) -> &str {
        "List the user's event listeners: connections the server keeps open to an outside event \
         stream, each starting its routine. Tells whether each is on and connected, why not, and \
         when it last heard an event."
    }

    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}, "additionalProperties": false})
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let rows = self.user.listeners().await?;
        let routines = self.user.event_routines().await?;
        let mut text = String::new();

        if rows.is_empty() {
            text.push_str("No listeners.");
        }

        for row in &rows {
            let routine_on = routines
                .iter()
                .any(|routine| routine.job.id == row.routine_id);
            let heard = row
                .last_event_at
                .map_or("never".to_owned(), |at| at.to_rfc3339());
            let _ = writeln!(
                text,
                "- {} (id: {}): {}. {}. routine: {}. last event: {heard}",
                row.name,
                row.id,
                standing(&self.app, row, routine_on),
                row.source,
                row.routine_id,
            );
        }

        Ok(ToolResult::success(ctx.tool_call_id, text.trim_end()))
    }
}

#[async_trait]
impl Tool for CreateListenerTool {
    fn name(&self) -> &str {
        CREATE
    }

    fn description(&self) -> &str {
        "Keep a connection open to an outside event stream and start a routine when something \
         matches: an HTTP stream, a WebSocket, an MQTT topic or a Tractive account. Load the \
         listener-setup skill first. Make its routine with event_routine, topic listeners. It is \
         made off unless enabled is true. Asks the user."
    }

    fn parameters(&self) -> Value {
        let text = |description: &str| json!({"type": "string", "minLength": 1, "maxLength": 200, "description": description});
        let pointer = json!({"type": "string", "pattern": "^/", "maxLength": 200, "description": "A JSON pointer, such as /device/state"});
        let pointers = json!({"type": "array", "items": pointer, "maxItems": MAX_FIELDS});
        let object = |properties: Value, required: Value| json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false});
        let secret = text("The name of a secret in Settings > Secrets");
        let auth = json!({
            "type": "object",
            "description": "Where the secret goes, as exactly one of these. Leave out for a public stream.",
            "properties": {
                "bearer": object(json!({"secret": secret}), json!(["secret"])),
                "basic": object(json!({"username": text("The user name"), "secret": secret}), json!(["username", "secret"])),
                "header": object(json!({"name": text("The header"), "secret": secret}), json!(["name", "secret"])),
                "query": object(json!({"name": text("The query parameter"), "secret": secret}), json!(["name", "secret"]))
            },
            "minProperties": 1,
            "maxProperties": 1,
            "additionalProperties": false
        });
        let url = |scheme: &str| json!({"type": "string", "maxLength": 2000, "description": format!("Starts with {scheme}://. Never put a key in it: use auth.")});
        let source = json!({
            "type": "object",
            "description": "Exactly one of these.",
            "properties": {
                "tractive": object(json!({
                    "email_secret": secret,
                    "password_secret": secret,
                    "signals": {"type": "array", "minItems": 1, "maxItems": 4, "items": {"type": "string", "enum": ["low_battery", "charging", "tracker_state", "power_saving_zone"]}}
                }), json!(["email_secret", "password_secret", "signals"])),
                "http": object(json!({
                    "url": url("https"),
                    "method": {"type": "string", "enum": ["get", "post"], "description": "get by default"},
                    "format": {"type": "string", "enum": ["json_lines", "server_sent_events"]},
                    "auth": auth
                }), json!(["url", "format"])),
                "websocket": object(json!({
                    "url": url("wss"),
                    "auth": auth,
                    "subscribe": {"type": "string", "maxLength": 2000, "description": "A message to send once connected. Never a secret."}
                }), json!(["url"])),
                "mqtt": object(json!({
                    "host": text("The broker's host name"),
                    "port": {"type": "integer", "minimum": 1, "maximum": 65535, "description": "8883 by default, always over TLS"},
                    "topic": text("A topic filter. Messages read as {topic, payload}."),
                    "login": object(json!({"username": text("The user name"), "password_secret": secret}), json!(["username", "password_secret"]))
                }), json!(["host", "topic"]))
            },
            "minProperties": 1,
            "maxProperties": 1,
            "additionalProperties": false
        });
        let rules = json!({
            "type": "object",
            "description": "Which messages start the routine; every new one without rules. Not for tractive.",
            "properties": {
                "filter": {
                    "type": "array",
                    "maxItems": MAX_FIELDS,
                    "description": "All must hold.",
                    "items": object(json!({
                        "field": pointer,
                        "op": {"type": "string", "enum": ["equals", "not_equals", "contains", "at_least", "at_most"]},
                        "value": {"type": ["string", "number", "boolean"]}
                    }), json!(["field", "op", "value"]))
                },
                "on_change": {
                    "type": "object",
                    "description": "Only when one of fields changes. The first value seen starts nothing.",
                    "properties": {
                        "fields": pointers,
                        "per": {"type": "string", "pattern": "^/", "maxLength": 200, "description": "The field that names the thing, when several share the stream"}
                    },
                    "required": ["fields"],
                    "additionalProperties": false
                },
                "id_field": {"type": "string", "pattern": "^/", "maxLength": 200, "description": "The field that tells messages apart. Without it, identical messages count once."},
                "include": {"type": "array", "items": pointer, "maxItems": MAX_FIELDS, "description": "The only fields the routine reads. All by default; leave private ones out."}
            },
            "additionalProperties": false
        });

        json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "minLength": 1, "maxLength": MAX_NAME, "description": "A short name, such as Dog tracker"},
                "routine": {"type": "string", "minLength": 36, "maxLength": 36, "description": "The id event_routine gave"},
                "source": source,
                "rules": rules,
                "enabled": {"type": "boolean", "description": "Whether to connect right away. Off by default."}
            },
            "required": ["name", "routine", "source"],
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let call = ctx.tool_call_id;
        let refuse = |why: &str| Ok(ToolResult::failure(call, format!("Not created: {why}")));

        if self.untrusted {
            return Ok(ToolResult::failure(call, UNTRUSTED));
        }

        let args: CreateArgs = match ctx.parse_args(CREATE) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(call, error.to_string())),
        };
        let name = match name_of(&args.name) {
            Ok(name) => name,
            Err(why) => return refuse(&why),
        };

        if let Err(error) = args.source.check() {
            return refuse(&error.to_string());
        }

        if let Err(why) = check_rules(&args.source, &args.rules) {
            return refuse(&why);
        }

        if let Err(why) = check_secrets(&self.user, &args.source).await {
            return refuse(&why);
        }

        let routine = match routine_of(&self.user, args.routine).await {
            Ok(routine) => routine,
            Err(why) => return refuse(&why),
        };

        if !self.approved.covers(call) {
            let mut fields = vec![field("Name", shown_text(name))];
            fields.extend(source_fields(&args.source));
            fields.push(field("Starts the routine", label(&routine)));
            fields.push(field("Turned", on_off(args.enabled)));
            return Ok(ask(call, "create a listener", fields));
        }

        let id = self
            .user
            .create_listener(NewListener {
                name,
                source: &args.source,
                rules: &args.rules,
                routine_id: args.routine,
                enabled: args.enabled,
            })
            .await?;
        self.app.listeners.refresh();

        Ok(ToolResult::success(
            call,
            format!(
                "Created the listener {name} (id: {id}), turned {}. listener_list tells how it \
                 is doing.",
                on_off(args.enabled)
            ),
        ))
    }
}

#[async_trait]
impl Tool for UpdateListenerTool {
    fn name(&self) -> &str {
        UPDATE
    }

    fn description(&self) -> &str {
        "Turn an event listener on or off, rename it or give it another routine. To change what \
         it connects to or its rules, delete it and make another. Asks the user."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": {"type": "string", "minLength": 36, "maxLength": 36, "description": "The id from listener_list"},
                "name": {"type": "string", "minLength": 1, "maxLength": MAX_NAME},
                "routine": {"type": "string", "minLength": 36, "maxLength": 36, "description": "An event routine with the topic listeners"},
                "enabled": {"type": "boolean"}
            },
            "required": ["id"],
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let call = ctx.tool_call_id;
        let refuse = |why: &str| Ok(ToolResult::failure(call, format!("Not changed: {why}")));

        if self.untrusted {
            return Ok(ToolResult::failure(call, UNTRUSTED));
        }

        let args: UpdateArgs = match ctx.parse_args(UPDATE) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(call, error.to_string())),
        };
        let rows = self.user.listeners().await?;
        let Some(row) = rows.iter().find(|row| row.id == args.id) else {
            return Ok(ToolResult::failure(call, UNKNOWN));
        };
        let name = match args.name.as_deref().map(name_of).transpose() {
            Ok(name) => name,
            Err(why) => return refuse(&why),
        };
        let mut fields = vec![field("Listener", shown_text(&row.name))];

        if let Some(name) = name {
            fields.push(field("New name", shown_text(name)));
        }

        if let Some(routine) = args.routine {
            match routine_of(&self.user, routine).await {
                Ok(routine) => fields.push(field("Starts the routine", label(&routine))),
                Err(why) => return refuse(&why),
            }
        }

        if let Some(enabled) = args.enabled {
            if enabled && let Err(why) = check_secrets(&self.user, &row.source).await {
                return refuse(&why);
            }

            fields.push(field("Turned", on_off(enabled)));
            fields.extend(source_fields(&row.source));
        }

        if fields.len() == 1 {
            return refuse("nothing to change was given.");
        }

        if !self.approved.covers(call) {
            return Ok(ask(call, "change a listener", fields));
        }

        let change = UpdateListener {
            name,
            routine_id: args.routine,
            enabled: args.enabled,
        };

        if !self.user.update_listener(args.id, change).await? {
            return Ok(ToolResult::failure(call, UNKNOWN));
        }

        match args.enabled {
            Some(false) => self.app.listeners.close(args.id),
            _ => self.app.listeners.refresh(),
        }

        Ok(ToolResult::success(call, "Changed."))
    }
}

#[async_trait]
impl Tool for DeleteListenerTool {
    fn name(&self) -> &str {
        DELETE
    }

    fn description(&self) -> &str {
        "Delete an event listener and close its connection. Its routine stays; delete that with \
         the cron tools. Asks the user."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": {"type": "string", "minLength": 36, "maxLength": 36, "description": "The id from listener_list"}
            },
            "required": ["id"],
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let call = ctx.tool_call_id;

        if self.untrusted {
            return Ok(ToolResult::failure(call, UNTRUSTED));
        }

        let args: DeleteArgs = match ctx.parse_args(DELETE) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(call, error.to_string())),
        };
        let rows = self.user.listeners().await?;
        let Some(row) = rows.iter().find(|row| row.id == args.id) else {
            return Ok(ToolResult::failure(call, UNKNOWN));
        };

        if !self.approved.covers(call) {
            let mut fields = vec![field("Listener", shown_text(&row.name))];
            fields.extend(source_fields(&row.source));
            return Ok(ask(call, "delete a listener", fields));
        }

        self.user.delete_listener(args.id).await?;
        self.app.listeners.close(args.id);

        Ok(ToolResult::success(call, "Deleted."))
    }
}
