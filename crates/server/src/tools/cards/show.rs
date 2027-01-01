//! Puts emails and kept files in the chat as a card the user opens, instead
//! of the model pasting them. The card is saved by the call's id and read
//! with `GetShownCard`; the model and older apps get a short text naming
//! what was shown.

use crate::{
    account::user::User,
    protocol::{EmailRef, FileRef, MailApp, ShownCard, ShownEmail},
};
use async_trait::async_trait;
use chrono::{DateTime, SecondsFormat, Utc};
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fmt::Write, sync::Arc};
use uuid::Uuid;

/// The tool's name, which the apps look for.
pub(crate) const NAME: &str = "show";
const MAX_SUBJECT: usize = 200;
const MAX_FROM: usize = 120;
const MAX_SNIPPET: usize = 200;

pub(crate) struct ShowTool {
    pub(crate) user: Arc<User>,
    /// The chat the run is in, whose deletion takes the card with it.
    pub(crate) chat: Uuid,
}

#[derive(Debug, Deserialize)]
struct Args {
    #[serde(default)]
    emails: Vec<RequestedEmail>,
    #[serde(default)]
    file_ids: Vec<String>,
}

/// An email as the model names it, with what it already read of it.
#[derive(Debug, Deserialize)]
struct RequestedEmail {
    app: MailApp,
    id: String,
    account: Option<String>,
    #[serde(default)]
    from: String,
    #[serde(default)]
    subject: String,
    date: Option<String>,
    #[serde(default)]
    snippet: String,
}

#[async_trait]
impl Tool for ShowTool {
    fn name(&self) -> &str {
        NAME
    }
    fn description(&self) -> &str {
        "Show emails or files kept in this chat to the user as a card they click to open and read in full. Use it when the user asks to see, open or show emails or documents, instead of pasting or summarizing them. Do not pass pictures just created in this turn by image_gen or image_edit, since they are already shown in the chat as a photo or album. Give each email's app and message id as the mail tool returned them, with its from, subject, date and a short snippet. Returns only what was shown."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "emails": {
                    "type": "array",
                    "description": "Emails to show, in the order to list them.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "app": { "type": "string", "enum": ["gmail", "outlook", "fastmail"] },
                            "id": { "type": "string", "description": "The message id: Gmail's messageId (not its threadId), Outlook's message id or Fastmail's email id." },
                            "account": { "type": "string", "description": "For Fastmail, the account argument the mail call used, when it gave one." },
                            "from": { "type": "string" },
                            "subject": { "type": "string" },
                            "date": { "type": "string", "description": "RFC 3339." },
                            "snippet": { "type": "string", "description": "One line of its text." }
                        },
                        "required": ["app", "id", "from", "subject"],
                        "additionalProperties": false
                    }
                },
                "file_ids": {
                    "type": "array",
                    "description": "Ids of files kept in this chat, such as documents or earlier files the user asked to see. Omit pictures created in this turn by image_gen or image_edit.",
                    "items": { "type": "string" }
                }
            },
            "additionalProperties": false
        })
    }
    fn humanize(&self, _args: &Value) -> String {
        "Showing".to_owned()
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let args: Args = match ctx.parse_args(NAME) {
            Ok(args) => args,
            Err(e) => return Ok(ToolResult::failure(ctx.tool_call_id, e.to_string())),
        };
        let count = args.emails.len() + args.file_ids.len();

        if count == 0 {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                "Show at least one email or file.".to_owned(),
            ));
        }

        let mut dropped = Vec::new();
        let emails = args
            .emails
            .into_iter()
            .filter_map(|requested| match shown_email(requested) {
                Ok(email) => Some(email),
                Err(reason) => {
                    dropped.push(reason);
                    None
                }
            })
            .collect();
        let mut files = Vec::new();

        for id in args.file_ids {
            match self.user.kept_file(self.chat, &id).await? {
                Some(file) => files.push(file),
                None => dropped.push(format!("file {id} is not kept in this chat")),
            }
        }

        let card = ShownCard { emails, files };

        if card.emails.is_empty() && card.files.is_empty() {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("Nothing could be shown: {}", dropped.join("; ")),
            ));
        }

        self.user
            .save_shown_card(self.chat, ctx.tool_call_id, &card)
            .await?;
        Ok(ToolResult::success(
            ctx.tool_call_id,
            summary(&card, &dropped),
        ))
    }
}

/// `requested` as its row shows it, or why it cannot be shown.
fn shown_email(requested: RequestedEmail) -> Result<ShownEmail, String> {
    let id = requested.id.trim();

    if requested.app == MailApp::Unknown || id.is_empty() {
        return Err(format!(
            "email {id:?} needs an app of gmail, outlook or fastmail and an id"
        ));
    }

    let date = requested
        .date
        .as_deref()
        .and_then(|date| DateTime::parse_from_rfc3339(date.trim()).ok())
        .map(|date| {
            date.with_timezone(&Utc)
                .to_rfc3339_opts(SecondsFormat::Secs, true)
        });
    Ok(ShownEmail {
        email: EmailRef {
            app: requested.app,
            id: id.to_owned(),
            account: requested
                .account
                .map(|account| account.trim().to_owned())
                .filter(|account| !account.is_empty()),
        },
        from: clip(&requested.from, MAX_FROM),
        subject: clip(&requested.subject, MAX_SUBJECT),
        date,
        snippet: clip(&requested.snippet, MAX_SNIPPET),
    })
}

/// What the model reads back, and what apps without the card show: a line
/// naming what was shown, then one line for each email or file.
fn summary(card: &ShownCard, dropped: &[String]) -> String {
    let mut parts = Vec::new();

    if !card.emails.is_empty() {
        parts.push(counted(card.emails.len(), "email"));
    }

    if !card.files.is_empty() {
        parts.push(counted(card.files.len(), "file"));
    }

    let mut text = format!("Shown: {}.", parts.join(" and "));

    for email in &card.emails {
        let subject = if email.subject.is_empty() {
            "(no subject)"
        } else {
            &email.subject
        };
        let _ = write!(text, "\n- {}: {subject}", email.from);

        if let Some(date) = &email.date {
            let _ = write!(text, " ({date})");
        }
    }

    for FileRef { name, .. } in &card.files {
        let _ = write!(text, "\n- {name}");
    }

    if !dropped.is_empty() {
        let _ = write!(text, "\nNot shown: {}.", dropped.join("; "));
    }

    text
}

fn counted(count: usize, what: &str) -> String {
    if count == 1 {
        format!("1 {what}")
    } else {
        format!("{count} {what}s")
    }
}

fn clip(text: &str, max: usize) -> String {
    text.trim()
        .chars()
        .take(max)
        .collect::<String>()
        .trim_end()
        .to_owned()
}
