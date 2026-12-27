//! What a routine's past runs leave in the model's context: the latest one whole, so the user can
//! answer it, and only the result of those before it.

use crate::{app::context::CTX_METADATA_KEY, routines::cron};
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
}

impl PastRun {
    /// What the model reads in place of the run.
    fn note(&self) -> String {
        let label = self.label.trim();
        let run = if label.is_empty() {
            "Routine run".to_owned()
        } else {
            format!("Routine run ({label})")
        };
        let result = self.result.trim();

        match (self.outcome, result) {
            (Outcome::Unfinished, _) => format!("{run} did not finish."),
            (_, "") => format!("{run} completed with no text output."),
            (_, result) => format!("{run}, the result:\n{result}"),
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
            let note = result_entry(&run, &entries[at]);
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

/// The result of `run`, which `opening` opened, as the entry that takes its place.
fn result_entry(run: &PastRun, opening: &ConversationEntry) -> ConversationEntry {
    ConversationEntry {
        kind: EntryKind::Developer {
            content: run.note(),
            tag: None,
            metadata: Some(json!({ RUN_KEY: run })),
        },
        timestamp: opening.timestamp,
    }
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

#[cfg(test)]
#[path = "../tests/routines_history.rs"]
mod tests;
