//! What a routine's past runs leave in the model's context: the latest one whole, so the user can
//! answer it, and only the result of those before it.

use crate::{
    app::context::CTX_METADATA_KEY,
    routines::{cron, wake},
};
use chrono::{DateTime, Utc};
use flashmind::core::{Conversation, ConversationEntry, EntryKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::mem;

/// The metadata key a run's opening entry, and later its result, holds its [`PastRun`] under.
const RUN_KEY: &str = "routine_run";

/// How a routine's run ended, for the runs after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    /// The user got its reply.
    Told,
    /// It had nothing to tell the user.
    Quiet,
    /// It failed, was stopped or waits for the user.
    Unfinished,
}

/// A run as later runs of its routine see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PastRun {
    pub routine: String,
    pub label: String,
    pub outcome: Outcome,
    pub result: String,
    /// It had read a chat that another person shared, which `result` can repeat.
    #[serde(default)]
    pub read_shared: bool,
}

impl PastRun {
    /// What the model reads in place of the run, which started at `started`.
    fn note(&self, started: DateTime<Utc>) -> String {
        let label = self.label.trim();
        let run = if label.is_empty() {
            "Routine run".to_owned()
        } else {
            format!("Routine run ({label})")
        };
        let run = format!("{run} on {}", started.format("%Y-%m-%d %H:%M UTC"));
        let result = self.result.trim();

        match (self.outcome, result) {
            (Outcome::Unfinished, "") => format!("{run} did not finish."),
            (Outcome::Unfinished, result) => {
                format!("{run} did not finish. What it did and said before it stopped:\n{result}")
            }
            (_, "") => format!("{run} completed with no text output."),
            (_, result) => format!("{run}, the result:\n{result}"),
        }
    }

    /// The entry that stands for the run, which started at `timestamp`.
    pub(crate) fn entry(&self, timestamp: DateTime<Utc>) -> ConversationEntry {
        ConversationEntry {
            kind: EntryKind::Developer {
                content: self.note(timestamp),
                tag: None,
                metadata: Some(json!({ RUN_KEY: self })),
            },
            timestamp,
        }
    }

    /// The run `entry` is tagged with, if any.
    fn of(entry: &ConversationEntry) -> Option<Self> {
        let EntryKind::Developer {
            metadata: Some(metadata),
            ..
        } = &entry.kind
        else {
            return None;
        };

        Self::deserialize(metadata.get(RUN_KEY)?).ok()
    }
}

/// Marks the last routine run in `conversation` as `run`, for [`shrink`] to find.
pub(crate) fn tag(conversation: &mut Conversation, run: &PastRun) {
    let opening = conversation
        .entries_mut()
        .iter_mut()
        .rev()
        .find(|entry| opens_run(entry));

    if let Some(ConversationEntry {
        kind: EntryKind::Developer { metadata, .. },
        ..
    }) = opening
    {
        match metadata {
            Some(Value::Object(metadata)) => {
                metadata.insert(RUN_KEY.to_owned(), json!(run));
            }
            _ => *metadata = Some(json!({ RUN_KEY: run })),
        }
    }
}

/// Records how a run that stopped to ask the user ended once they answered, after what it did
/// before. `read_shared` is as for [`PastRun`]. Does nothing when the answered turn is not a
/// routine's.
pub(crate) fn finish_answered(
    conversation: &mut Conversation,
    outcome: Outcome,
    result: &str,
    read_shared: bool,
) {
    let entries = conversation.entries();
    let Some(start) = entries.iter().rposition(opens_run) else {
        return;
    };

    if run_end(entries, start) < entries.len() {
        return;
    }

    if let Some(run) = PastRun::of(&entries[start]) {
        let result = [run.result.trim(), result.trim()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        let run = PastRun {
            outcome,
            result,
            read_shared: run.read_shared || read_shared,
            ..run
        };
        tag(conversation, &run);
    }
}

/// Whether `conversation` has a run of any routine that had read a shared chat.
pub(crate) fn read_shared(conversation: &Conversation) -> bool {
    let mut runs = conversation.entries().iter().filter_map(PastRun::of);
    runs.any(|run| run.read_shared)
}

/// Replaces each tagged run of `routine` with its result, and drops all its quiet results but the
/// newest.
pub(crate) fn shrink(conversation: &mut Conversation, routine: &str) {
    let entries = conversation.entries_mut();
    let mut at = 0;

    while at < entries.len() {
        if opens_run(&entries[at])
            && let Some(run) = PastRun::of(&entries[at]).filter(|run| run.routine == routine)
        {
            let end = run_end(entries, at);
            let note = run.entry(entries[at].timestamp);
            entries.splice(at..end, [note]);

            // The opening entry also sent context, such as the skills, that later turns left out
            // as already there. Without their record of it the next turn sends it again.
            entries[at + 1..].iter_mut().for_each(forget_sent_context);
        }

        at += 1;
    }

    let mut newest_seen = false;
    let mut kept: Vec<bool> = entries
        .iter()
        .rev()
        .map(|entry| {
            let quiet = PastRun::of(entry)
                .is_some_and(|run| run.routine == routine && run.outcome == Outcome::Quiet);
            !quiet || !mem::replace(&mut newest_seen, true)
        })
        .collect();

    entries.retain(|_| kept.pop().unwrap_or(true));
}

/// Whether `context` holds a conversation with the user rather than only standalone routine runs.
pub(crate) fn has_conversation(context: &Conversation) -> bool {
    let mut scheduled = false;

    for entry in context.entries() {
        match &entry.kind {
            EntryKind::Developer { content, tag, .. } => {
                if tag.as_deref() == Some("summary") {
                    return true;
                }

                scheduled = cron::scheduled_label(content).is_some()
                    || wake::woken_label(content).is_some();
            }
            EntryKind::User { content, .. } => {
                let was_scheduled =
                    mem::take(&mut scheduled) || cron::legacy_scheduled_label(content).is_some();

                if !was_scheduled {
                    return true;
                }
            }
            _ => {}
        }
    }

    false
}

/// Whether `entry` opens a routine's run, rather than being the result of one.
fn opens_run(entry: &ConversationEntry) -> bool {
    matches!(
        &entry.kind,
        EntryKind::Developer { content, .. } if cron::scheduled_label(content).is_some()
    )
}

/// Where the run that opens at `start` ends: before the next turn and what opens it.
fn run_end(entries: &[ConversationEntry], start: usize) -> usize {
    let next_turn = entries
        .iter()
        .enumerate()
        .skip(start)
        .filter(|(_, entry)| entry.is_user())
        .nth(1);
    let Some((mut end, _)) = next_turn else {
        return entries.len();
    };

    while matches!(entries[end - 1].kind, EntryKind::Developer { .. }) {
        end -= 1;
    }

    end
}

/// Takes out of `entry` the record of the context sections its turn sent.
fn forget_sent_context(entry: &mut ConversationEntry) {
    if let EntryKind::Developer {
        metadata: Some(Value::Object(metadata)),
        ..
    } = &mut entry.kind
    {
        metadata.remove(CTX_METADATA_KEY);
    }
}
