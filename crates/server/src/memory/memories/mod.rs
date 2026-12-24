//! Long-term memory about each user: recall, the per-chat profile, learning after each chat and curation per scope.
//! Memory text is never logged.

mod curation;
mod prompts;
#[cfg(test)]
pub(crate) use curation::profile_facts;
pub(crate) use curation::{
    CurateOp, LearnKind, LearnOp, Step, core_ids, current, languages, parse_curation,
    parse_learn_ops, plan_curation, profile,
};
pub(crate) use prompts::{
    LEARN_RULES, LOG_MERGE_SYSTEM, curate_prompt, curate_system, log_merge_prompt, reading_prompt,
};
pub use prompts::{Reading, ReadingKind};

pub mod embeddings;
mod google_embedding;
pub(crate) mod graph;
pub mod moves;
mod needs;
pub(crate) mod routed_embedding;

pub(crate) mod did;
pub(crate) mod keeper;
mod when;
pub(crate) use when::{asks_about_past, local_hour, mentioned_span};

#[cfg(test)]
pub(crate) use needs::ScopeNeed;
pub(crate) use needs::{MAX_SCOPES_PER_SWEEP, ScopeState, Signal, crowded_scopes, curation_needs};

use crate::{
    app::App,
    protocol::MemorySource,
    store::{MemoryKind, MemoryRef, MemoryRow, Scope, Validity},
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde_json::{Value, json};
use std::{
    fmt::{self},
    sync::Arc,
    time::Duration,
};
use tokio::time::{error::Elapsed, interval};
use uuid::Uuid;

/// Mail and Slack sync run in the background, so a slow model can take its time.
pub(crate) const READING_LEARN_TIMEOUT: Duration = Duration::from_secs(90);
pub(crate) const CURATE_TIMEOUT: Duration = Duration::from_secs(90);
/// Room for a curation answer: up to `MAX_CURATE_OPS` ops over a full batch, with merged text.
pub(crate) const CURATE_MAX_TOKENS: u32 = 16_000;
// Memory store scores are `1 - distance / 2` over unit vectors, plus up to
// 0.3 for shared words in a search. Their thresholds are per embedding
// model, in `embeddings`.
const MAX_LEARN_OPS: usize = 5;
const MAX_TURN_CHARS: usize = 1500;
/// Earlier turns the extractor sees to resolve "she" or "that place".
pub const LEARN_CONTEXT_TURNS: usize = 3;
/// How often each user's memories are filed into categories.
pub(crate) const FILE_SWEEP: Duration = Duration::from_secs(60 * 60);
/// How often each user's memories are checked for curation needs.
pub(crate) const CURATE_SWEEP: Duration = Duration::from_secs(12 * 60 * 60);
/// How often each user's finished task logs are merged into summaries.
pub(crate) const LOG_MERGE_SWEEP: Duration = Duration::from_secs(24 * 60 * 60);
/// When to look again after a pass was skipped because background calls are paused.
pub(crate) const LOG_MERGE_PAUSED: Duration = Duration::from_secs(60 * 60);
/// How long a chat's logs of a day stay unchanged before the task is taken as over.
pub(crate) const LOG_IDLE: Duration = Duration::from_secs(3 * 60 * 60);
/// How recent a chat's logs must be for the sweep to merge them; `thingy-admin merge-logs`
/// merges older ones.
pub(crate) const LOG_SWEPT: Duration = Duration::from_secs(2 * 24 * 60 * 60);
/// How often memories whose days ended are deleted.
const PURGE_SWEEP: Duration = Duration::from_secs(60 * 60);

/// A learned skill nobody loaded for this long is switched off.
pub const SKILL_IDLE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Newest memories one curation pass reads.
pub(crate) const MAX_CURATED: usize = 200;
const MAX_CURATE_OPS: usize = 40;
/// Most memories curation may put in the profile.
const MAX_CORE: usize = 15;

/// Most memories one hourly sweep files, and how many it asks Jev about at once.
pub(crate) const MAX_FILED: usize = 200;
pub(crate) const FILE_CONCURRENCY: usize = 8;
pub(crate) const FILE_QUESTION: &str = "Which category does this memory about the user belong in? Pick the one a search for it would look in.";
/// `FILE_QUESTION` for one of several numbered memories filed together.
pub(crate) fn file_question_for(number: &str) -> String {
    format!(
        "Which category does memory {number} about the user belong in? Pick the one a search for it would look in."
    )
}
/// What each of `MEMORY_CATEGORIES` holds, as Jev reads it.
pub(crate) const FILING: [(&str, &str); 7] = [
    (
        "identity",
        "Who the user is: name, age, birthday, languages, nationality, home city, health, and pets.",
    ),
    (
        "people",
        "Another person in the user's life and how they relate: family, partner, friends, colleagues, their names, birthdays and details.",
    ),
    (
        "preference",
        "Likes, dislikes, tastes, diet, brands, and how the user wants Thingy to answer or act.",
    ),
    (
        "work",
        "Job, employer, role, team, clients, ongoing projects, studies and career goals.",
    ),
    (
        "place",
        "Places the user uses or goes to: home and office addresses, usual shops, restaurants, gyms, doctors.",
    ),
    (
        "plan",
        "Anything tied to dates: trips, stays, visits, appointments, events, deadlines, and past trips.",
    ),
    (
        "routine",
        "Recurring habits and schedules: workouts, commutes, weekly meetings, sleep, regular errands.",
    ),
];
/// Longest profile, in characters.
const MAX_PROFILE_CHARS: usize = 1500;
/// The line a profile starts with, also how a chat finds the one it last got.
pub(crate) const PROFILE_HEADER: &str =
    "What Thingy remembers about the user (background, not a topic; `memory` recall finds more):";
/// Most dated facts holding today that the profile shows.
const MAX_NOW: usize = 5;
/// Ends a profile fact that holds today.
pub(crate) const NOW_MARK: &str = " (holds now)";
/// The profile's line, under its header, when it shows a fact that holds now.
const NOW_RULE: &str = "A fact marked (holds now) is true today and, until it ends, wins over any other fact here it contradicts, such as where the user is.";
/// A memory matched against a query.
#[derive(Debug, Clone)]
pub struct Hit {
    pub id: String,
    pub content: String,
    pub category: String,
    pub source: MemorySource,
    /// `YYYY-MM-DD` of the last change.
    pub date: String,
    pub valid: Validity,
    /// The words it was learned from, when known.
    pub quote: Option<String>,
    /// The chat it was learned in, when known.
    pub chat: Option<Uuid>,
    /// The mailbox's id of the email it was learned from, when known.
    pub email: Option<String>,
    pub scope: Scope,
    /// When it happened or was said, to the hour.
    pub at: DateTime<Utc>,
    pub kind: MemoryKind,
    /// When it last changed, when known.
    pub changed: Option<DateTime<Utc>>,
    /// Related chats, emails, MCP server records, apps, files and URLs.
    pub refs: Vec<MemoryRef>,
}

impl Hit {
    /// What a `memory` recall returns for this memory as Markdown, its time in `zone`.
    pub fn to_markdown(&self, scope: Option<&str>, zone: Tz) -> String {
        self.format_markdown(scope, zone, None, None)
    }

    /// What a `memory` history entry returns as Markdown, with when it was replaced.
    pub fn history_markdown(&self, zone: Tz, replaced: &str, forgotten: Option<&str>) -> String {
        self.format_markdown(None, zone, Some(replaced), forgotten)
    }

    fn format_markdown(
        &self,
        scope: Option<&str>,
        zone: Tz,
        replaced: Option<&str>,
        forgotten: Option<&str>,
    ) -> String {
        let at = local_hour(self.at, zone);
        let mut head = format!(
            "- [{}] ({}, {}, {}, {}",
            self.id,
            self.kind.as_ref(),
            self.category,
            at,
            self.source.as_ref()
        );

        if at.get(..10) != Some(self.date.as_str()) {
            head.push_str(", updated ");
            head.push_str(&self.date);
        }

        head.push_str(") ");
        head.push_str(&self.content);

        let mut meta = Vec::new();

        if let Some(scope) = scope {
            meta.push(format!("scope: {scope}"));
        }

        match (self.valid.from, self.valid.until) {
            (Some(from), Some(until)) => meta.push(format!("valid: {from}..{until}")),
            (Some(from), None) => meta.push(format!("valid_from: {from}")),
            (None, Some(until)) => meta.push(format!("valid_until: {until}")),
            (None, None) => {}
        }

        if let Some(chat) = self.chat {
            meta.push(format!("chat: {chat}"));
        }

        if let Some(email) = &self.email {
            meta.push(format!("email: {email}"));
        }

        if !self.refs.is_empty() {
            let refs = self
                .refs
                .iter()
                .map(MemoryRef::compact)
                .collect::<Vec<_>>()
                .join(", ");
            meta.push(format!("refs: {refs}"));
        }

        if let Some(quote) = &self.quote {
            meta.push(format!("quote: \"{quote}\""));
        }

        if let Some(replaced) = replaced {
            meta.push(format!("replaced: {replaced}"));
        }

        if let Some(reason) = forgotten {
            meta.push(format!("forgotten: {reason}"));
        }

        if meta.is_empty() {
            head
        } else {
            format!("{head}\n  {}", meta.join(" | "))
        }
    }
}

/// One user message and Thingy's reply to it.
pub struct Turn {
    pub message: String,
    pub reply: String,
    /// What Thingy did in the user's apps during the turn, such as sending an email.
    pub actions: Vec<String>,
}

/// The turn as Jev reads it, each side clipped to `MAX_TURN_CHARS`.
impl fmt::Display for Turn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "User: {}\n\nAssistant: {}",
            clip(&self.message, MAX_TURN_CHARS),
            clip(&self.reply, MAX_TURN_CHARS)
        )?;
        write_actions(f, &self.actions)
    }
}

/// The actions of a turn as a list under "Thingy did:".
fn write_actions(out: &mut impl fmt::Write, actions: &[String]) -> fmt::Result {
    if actions.is_empty() {
        return Ok(());
    }

    write!(out, "\n\nThingy did:")?;

    for action in actions {
        write!(out, "\n- {action}")?;
    }

    Ok(())
}

/// A finished turn, as Jev scores it and follow-ups read it.
pub struct Exchange {
    /// The chat it happened in, kept as the origin of what it teaches.
    pub session_id: String,
    /// When the turn started and ended, for resolving "yesterday at 6".
    pub started: DateTime<Utc>,
    pub ended: DateTime<Utc>,
    /// The user's time zone, UTC when unknown.
    pub zone: Tz,
    /// Turns before the latest, oldest first, only for context.
    pub earlier: Vec<Turn>,
    pub latest: Turn,
}

/// Where `remember` put a fact.
pub struct Remembered {
    pub id: String,
    /// Whether it replaced a memory that said the same.
    pub replaced: bool,
}

/// Deletes memories of every user whose days ended a while ago, and switches off skills nobody
/// loaded for `SKILL_IDLE`, once an hour.
pub fn start_purge(app: Arc<App>) {
    tokio::spawn(async move {
        let mut interval = interval(PURGE_SWEEP);

        loop {
            interval.tick().await;

            match app.store.purge_ended_memories().await {
                Ok(0) => {}
                Ok(purged) => log::info!("purged {purged} ended memories"),
                Err(error) => log::warn!("unable to purge ended memories: {error}"),
            }

            match app.store.retire_unused_skills(SKILL_IDLE).await {
                Ok(0) => {}
                Ok(retired) => log::info!("switched off {retired} unused skills"),
                Err(error) => log::warn!("unable to switch off unused skills: {error}"),
            }
        }
    });
}

/// A memory change made by `learn`, shown in the chat as its memory tool.
#[derive(Debug)]
pub struct Learned {
    pub change: Change,
    pub id: String,
    /// The new text, or the forgotten one.
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Stored,
    Updated,
    Forgotten,
}

impl Change {
    /// The `memory` action that makes the same change.
    pub fn action(self) -> &'static str {
        match self {
            Change::Stored => "store",
            Change::Updated => "update",
            Change::Forgotten => "forget",
        }
    }
}

impl Learned {
    /// The arguments of the `memory` call that makes the same change.
    pub fn arguments(&self) -> Value {
        let action = self.change.action();

        match self.change {
            Change::Forgotten => json!({"action": action, "id": self.id}),
            _ => json!({"action": action, "id": self.id, "content": self.content}),
        }
    }

    /// Matches what the memory tools return.
    pub fn output(&self) -> String {
        match self.change {
            Change::Stored => format!("Stored memory {}: {}", self.id, self.content),
            Change::Updated => format!("Updated memory {}: {}", self.id, self.content),
            Change::Forgotten => format!("Forgot memory {}: {}", self.id, self.content),
        }
    }
}

/// Logs how a learning attempt went and returns its changes, none on failure.
pub(crate) fn settle(user: &str, outcome: Result<Result<Vec<Learned>>, Elapsed>) -> Vec<Learned> {
    match outcome {
        Ok(Ok(learned)) => {
            if !learned.is_empty() {
                log::info!("memory learned {} change(s); user={user}", learned.len());
            }

            learned
        }
        Ok(Err(error)) => {
            log::info!("memory learning skipped: {error}");
            Vec::new()
        }
        Err(_) => {
            log::info!("memory learning timed out");
            Vec::new()
        }
    }
}

pub(crate) fn clip(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

pub(crate) fn hit(row: MemoryRow) -> Hit {
    let chat = row
        .origin
        .as_ref()
        .and_then(|origin| origin.chat(row.source));
    let email = row
        .origin
        .as_ref()
        .and_then(|origin| origin.email(row.source))
        .map(str::to_owned);
    Hit {
        chat,
        email,
        changed: row.changed_at(),
        date: row.updated().to_owned(),
        id: row.id,
        content: row.content,
        category: row.category,
        source: row.source,
        valid: row.valid,
        quote: row.origin.and_then(|origin| origin.quote),
        scope: row.scope,
        at: row.at,
        kind: row.kind,
        refs: row.refs,
    }
}

/// How a memory's days read in a prompt, empty for a lasting fact.
pub(crate) fn days(valid: &Validity) -> String {
    match (valid.from, valid.until) {
        (None, None) => String::new(),
        (Some(from), None) => format!(" (from {from})"),
        (None, Some(until)) => format!(" (until {until})"),
        (Some(from), Some(until)) => format!(" ({from} to {until})"),
    }
}

#[cfg(test)]
#[path = "../../tests/memory_memories.rs"]
mod tests;
