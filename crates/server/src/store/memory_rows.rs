//! A stored memory, its validity and where it came from.

use super::Scope;
use crate::protocol::MemorySource;
use chrono::{DateTime, NaiveDate, Utc};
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

    /// The step by step log of what happened, which automatic recall leaves to the `memory`
    /// tool; a summary of it is recalled instead.
    pub fn is_log(self) -> bool {
        matches!(self, MemoryKind::Event | MemoryKind::Action)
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
}

impl MemoryRow {
    /// `YYYY-MM-DD` of the last change.
    pub fn updated(&self) -> &str {
        self.updated_at.get(..10).unwrap_or_default()
    }
}
