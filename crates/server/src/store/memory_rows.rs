//! A stored memory, its validity and where it came from.

use super::Scope;
use crate::{memory::memories::did::redact, protocol::MemorySource};
use anyhow::{Result, bail};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt;
use strum::VariantNames;
use uuid::Uuid;

/// The categories Jev files a memory under, with what each holds.
pub(crate) const MEMORY_CATEGORIES: &[&str] = &[
    "identity",
    "people",
    "preference",
    "work",
    "place",
    "plan",
    "routine",
];

/// Whether a memory last changed at `changed` was there as it is before `bound`. Without
/// a bound every memory was; with one, a memory of unknown time was not.
pub(crate) fn kept_before(changed: Option<DateTime<Utc>>, bound: Option<DateTime<Utc>>) -> bool {
    match bound {
        None => true,
        Some(bound) => changed.is_some_and(|changed| changed < bound),
    }
}

/// Category a memory has until Jev files it; the hourly sweep refiles these.
pub(crate) const UNFILED: &str = "unfiled";

/// The days a fact holds, like the dates of a trip. Both open by default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Validity {
    pub from: Option<NaiveDate>,
    pub until: Option<NaiveDate>,
}

impl Validity {
    /// Whether the fact no longer holds on `today`.
    pub fn ended(&self, today: NaiveDate) -> bool {
        self.until.is_some_and(|until| until < today)
    }
}

/// How the reference of a memory from a read of a whole mailbox or calendar starts.
pub(crate) const READ_PREFIX: &str = "read:";

/// Where a memory was picked up: source chat, email or Slack thread, and the quoted words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origin {
    /// The session id, email id or Slack thread id, by the memory's source.
    pub reference: String,
    pub quote: Option<String>,
}

impl Origin {
    /// The chat a memory of `source` was learned in; emails, Slack threads and mailbox reads
    /// are not chats.
    pub fn chat(&self, source: MemorySource) -> Option<Uuid> {
        match source {
            MemorySource::User {} | MemorySource::Learned {} => self.reference.parse().ok(),
            MemorySource::Email {} | MemorySource::Slack {} => None,
        }
    }

    /// The mailbox's id of the email a memory of `source` was learned from; a read of a whole
    /// mailbox is not one email.
    pub fn email(&self, source: MemorySource) -> Option<&str> {
        (source == (MemorySource::Email {}) && !self.reference.starts_with(READ_PREFIX))
            .then_some(self.reference.as_str())
    }

    /// Converts a specific chat, email or Slack origin into a structured reference; bulk reads
    /// return `None`.
    pub fn to_memory_ref(&self, source: MemorySource) -> Option<MemoryRef> {
        let reference = self.reference.trim();

        if reference.is_empty() || reference.starts_with(READ_PREFIX) {
            return None;
        }

        match source {
            MemorySource::User {} | MemorySource::Learned {} => {
                self.chat(source).map(|chat| MemoryRef {
                    kind: MemoryRefKind::Chat,
                    id: chat.to_string(),
                    source: None,
                    label: None,
                })
            }
            MemorySource::Email {} => Some(MemoryRef {
                kind: MemoryRefKind::Email,
                id: reference.to_owned(),
                source: None,
                label: None,
            }),
            MemorySource::Slack {} => Some(MemoryRef {
                kind: MemoryRefKind::Slack,
                id: reference.to_owned(),
                source: Some("slack".to_owned()),
                label: None,
            }),
        }
    }
}

/// Most structured references stored on one memory.
pub(crate) const MAX_MEMORY_REFS: usize = 10;
const MAX_REF_ID_CHARS: usize = 300;
const MAX_REF_SOURCE_CHARS: usize = 80;
const MAX_REF_LABEL_CHARS: usize = 160;

/// What kind of external record a memory points to.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    strum::EnumString,
    strum::AsRefStr,
    strum::IntoStaticStr,
    strum::Display,
    strum::VariantNames,
)]
#[strum(serialize_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum MemoryRefKind {
    Chat,
    Email,
    Slack,
    Calendar,
    Mcp,
    App,
    File,
    Url,
}

/// A structured pointer from a memory to a chat, email, MCP resource, app item, file or URL.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryRef {
    pub kind: MemoryRefKind,
    /// Identifier or locator: chat UUID, email message id, issue key, file path or URL.
    pub id: String,
    /// Where it lives: email provider (`gmail`, `fastmail`, `outlook`), MCP server name, app slug or device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Short human-readable context such as account address, subject, title or tool name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl MemoryRef {
    /// Strict JSON Schema for an optional `refs` array parameter in tool calls.
    pub(crate) fn schema() -> Value {
        json!({
            "type": "array",
            "maxItems": MAX_MEMORY_REFS,
            "description": "Related references pointing to where this came from or can be checked: chat id, email message id (with source like gmail/fastmail/outlook), Slack thread, calendar event, MCP server record (with source set to the MCP server name), connected app record, file or URL.",
            "items": {
                "type": "object",
                "properties": {
                    "kind": {
                        "type": "string",
                        "enum": MemoryRefKind::VARIANTS,
                        "description": "Kind of referenced record."
                    },
                    "id": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": MAX_REF_ID_CHARS,
                        "description": "Record identifier: chat UUID, email message id, issue key, file path or URL."
                    },
                    "source": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": MAX_REF_SOURCE_CHARS,
                        "description": "Provider, MCP server name, app slug or device (e.g. \"gmail\", \"fastmail\", \"outlook\", \"linear\", \"mac\")."
                    },
                    "label": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": MAX_REF_LABEL_CHARS,
                        "description": "Short context such as account address, subject, channel or title."
                    }
                },
                "required": ["kind", "id"],
                "additionalProperties": false
            }
        })
    }

    /// Validates, redacts and deduplicates a `refs` JSON array from a tool call.
    pub(crate) fn parse_list(value: &Value) -> Result<Vec<Self>> {
        let items = value
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("refs must be an array"))?;

        if items.len() > MAX_MEMORY_REFS {
            bail!("refs must have at most {MAX_MEMORY_REFS} items");
        }

        let mut parsed = Vec::with_capacity(items.len());

        for item in items {
            let raw: Self = serde_json::from_value(item.clone())
                .map_err(|error| anyhow::anyhow!("invalid ref: {error}"))?;
            parsed.push(raw.cleaned()?);
        }

        Ok(merge_refs(&[], &parsed))
    }

    fn cleaned(self) -> Result<Self> {
        let id = clean_field(&self.id, MAX_REF_ID_CHARS, "ref id", true)?;
        let source = self
            .source
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| clean_field(s, MAX_REF_SOURCE_CHARS, "ref source", false))
            .transpose()?;
        let label = self
            .label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| clean_field(s, MAX_REF_LABEL_CHARS, "ref label", false))
            .transpose()?;

        if self.kind == MemoryRefKind::Chat && id.parse::<Uuid>().is_err() {
            bail!("chat ref id must be a chat UUID");
        }

        Ok(Self {
            kind: self.kind,
            id,
            source,
            label,
        })
    }

    /// Compact inline label for prompt context, e.g. `email(gmail): 194ab` or `mcp(linear): ENG-12`.
    pub(crate) fn compact(&self) -> String {
        let mut out = String::new();
        out.push_str(self.kind.as_ref());

        if let Some(source) = &self.source {
            out.push('(');
            out.push_str(source);
            out.push(')');
        }

        out.push_str(": ");
        out.push_str(&self.id);

        if let Some(label) = &self.label {
            out.push_str(" [");
            out.push_str(label);
            out.push(']');
        }

        out
    }

    fn key(&self) -> (MemoryRefKind, String, String) {
        (
            self.kind,
            self.source
                .as_deref()
                .map(str::to_lowercase)
                .unwrap_or_default(),
            self.id.clone(),
        )
    }
}

impl fmt::Display for MemoryRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.compact())
    }
}

fn clean_field(raw: &str, max: usize, name: &str, required: bool) -> Result<String> {
    let text = redact(raw.trim());

    if required && text.is_empty() {
        bail!("{name} must be a nonempty string");
    }

    if text.chars().count() > max {
        bail!("{name} must be at most {max} characters");
    }

    if text.chars().any(char::is_control) {
        bail!("{name} must not contain control characters");
    }

    Ok(text)
}

/// Unions two slices of references, deduplicating by `(kind, source, id)` and keeping at most
/// `MAX_MEMORY_REFS`. Incoming entries with a `source` upgrade a bare same-`(kind, id)` entry
/// without a `source`, and non-empty labels are preserved.
pub fn merge_refs(existing: &[MemoryRef], incoming: &[MemoryRef]) -> Vec<MemoryRef> {
    let mut out: Vec<MemoryRef> = Vec::new();

    for item in existing.iter().chain(incoming.iter()) {
        if item.id.trim().is_empty() {
            continue;
        }

        let key = item.key();

        if let Some(found) = out.iter_mut().find(|cur| cur.key() == key) {
            if found.label.is_none() && item.label.is_some() {
                found.label.clone_from(&item.label);
            }
            continue;
        }

        // If an existing ref for the same (kind, id) lacked a source and the new one supplies it,
        // upgrade in place instead of keeping both.
        if item.source.is_some()
            && let Some(found) = out
                .iter_mut()
                .find(|cur| cur.kind == item.kind && cur.id == item.id && cur.source.is_none())
        {
            found.source.clone_from(&item.source);
            if found.label.is_none() && item.label.is_some() {
                found.label.clone_from(&item.label);
            }
            continue;
        }

        // Conversely, skip a bare (source: None) ref when a sourced ref for the same (kind, id) exists.
        if item.source.is_none()
            && out
                .iter()
                .any(|cur| cur.kind == item.kind && cur.id == item.id && cur.source.is_some())
        {
            continue;
        }

        out.push(item.clone());
    }

    if out.len() > MAX_MEMORY_REFS {
        let drop = out.len() - MAX_MEMORY_REFS;
        out.drain(..drop);
    }

    out
}

/// What a memory records, besides the category it is filed under.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    strum::EnumString,
    strum::AsRefStr,
    strum::Display,
    strum::VariantNames,
)]
#[strum(serialize_all = "snake_case")]
pub enum MemoryKind {
    #[default]
    Fact,
    Preference,
    Person,
    Plan,
    Event,
    Action,
    Decision,
    /// One memory for a task's logs, written once the chat is over.
    Summary,
}

impl MemoryKind {
    /// Kinds that record what happened at a time, which curation leaves alone.
    pub fn is_record(self) -> bool {
        matches!(
            self,
            MemoryKind::Event | MemoryKind::Action | MemoryKind::Decision | MemoryKind::Summary
        )
    }

    /// The step by step log of what Thingy did, which automatic recall leaves to the `memory`
    /// tool; a summary of it is recalled instead.
    pub fn is_log(self) -> bool {
        self == MemoryKind::Action
    }

    /// Something that happened once, which says nothing lasting for the profile and the graph.
    pub fn is_episode(self) -> bool {
        matches!(self, MemoryKind::Event | MemoryKind::Action)
    }

    /// The kind to keep for something that holds on `valid`: a fact with a last day is a plan,
    /// which stays as history once it is over.
    pub fn on(self, valid: &Validity) -> Self {
        match self {
            MemoryKind::Fact if valid.until.is_some() => MemoryKind::Plan,
            kind => kind,
        }
    }

    /// Whether the store deletes it a while after its days end; records and plans stay as history.
    pub fn expires(self) -> bool {
        !self.is_record() && self != MemoryKind::Plan
    }
}

#[derive(Debug, Clone)]
pub struct MemoryRow {
    pub id: String,
    pub content: String,
    pub category: String,
    pub source: MemorySource,
    /// `YYYY-MM-DD HH:MM:SS` in UTC.
    pub updated_at: String,
    pub valid: Validity,
    pub origin: Option<Origin>,
    /// Picked by curation as part of the profile every chat starts with.
    pub core: bool,
    pub scope: Scope,
    /// When it happened or was said, to the hour; the creation time for older memories.
    pub at: DateTime<Utc>,
    pub kind: MemoryKind,
    /// The summary a log was merged into.
    pub merged_into: Option<String>,
    /// Related chats, emails, MCP server records, apps, files and URLs.
    pub refs: Vec<MemoryRef>,
}

impl MemoryRow {
    /// `YYYY-MM-DD` of the last change.
    pub fn updated(&self) -> &str {
        self.updated_at.get(..10).unwrap_or_default()
    }
}
