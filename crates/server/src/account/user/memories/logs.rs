//! Merging the log of a finished task into one summary memory, which automatic recall finds in
//! place of the steps. The steps stay for the `memory` tool. Memory text is never logged.

use super::super::User;
use crate::{
    agent::metering::as_agent,
    memory::memories::{LOG_MERGE_SYSTEM, clip, local_hour, log_merge_prompt},
    memory::starters::Generator,
    protocol::{AgentAction, AgentName, MemorySource},
    store::{Fact, MemoryKind, MemoryRow, Origin, Scope, merge_refs},
};
use anyhow::{Result, bail};
use chrono::{DateTime, NaiveDate, Utc};
use std::{collections::BTreeMap, time::Duration};
use uuid::Uuid;

/// Most log memories one summary is written from; more get summaries of their own.
const MAX_MERGED: usize = 60;
/// Longest summary kept, in characters.
const MAX_SUMMARY_CHARS: usize = 600;

/// What a merge pass does with the clusters it finds.
#[derive(Clone, Copy)]
pub(crate) enum Merge<'a> {
    /// Only counts them.
    DryRun,
    /// Writes a summary of each with this model.
    Apply(Generator<'a>),
}

/// What a merge pass found and did, in counts only.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Merged {
    /// Groups of a chat's logs on one day, with at least two logs.
    pub(crate) clusters: usize,
    pub(crate) logs: usize,
    /// Summaries written.
    pub(crate) summaries: usize,
}

impl User {
    /// Merges each chat's unmerged logs of one local day into a summary, once its newest log is
    /// older than `idle`, so the chat is taken as over. With `within`, logs older than that are
    /// left to the admin command, so a first sweep does not merge years of them at once.
    pub(crate) async fn merge_logs(
        &self,
        merge: Merge<'_>,
        idle: Duration,
        within: Option<Duration>,
    ) -> Result<Merged> {
        let zone = self.zone().await;
        let now = Utc::now();
        let quiet_since = now - idle;
        let recent_since = within.map(|within| now - within);
        let mut clusters: BTreeMap<(Uuid, NaiveDate), Vec<MemoryRow>> = BTreeMap::new();

        for row in self.memory_rows().await? {
            if !row.kind.is_log() || row.merged_into.is_some() {
                continue;
            }

            let Some(chat) = row
                .origin
                .as_ref()
                .and_then(|origin| origin.chat(row.source))
            else {
                continue;
            };
            let day = row.at.with_timezone(&zone).date_naive();
            clusters.entry((chat, day)).or_default().push(row);
        }

        let mut merged = Merged::default();

        for ((chat, day), mut logs) in clusters {
            let newest = logs.iter().filter_map(changed_at).max();

            let Some(newest) = newest else {
                continue;
            };

            if logs.len() < 2
                || newest > quiet_since
                || recent_since.is_some_and(|since| newest < since)
            {
                continue;
            }

            logs.sort_by_key(|row| row.at);
            merged.clusters += 1;

            // All in this pass: the next one is a day away, maybe past `within`.
            for part in logs.chunks(MAX_MERGED).filter(|part| part.len() >= 2) {
                merged.logs += part.len();

                let Merge::Apply(generator) = merge else {
                    continue;
                };

                match self.summarize_logs(generator, chat, day, part).await {
                    Ok(()) => merged.summaries += 1,
                    Err(error) => log::info!("memory log merge skipped: {error}; user={self}"),
                }
            }
        }

        Ok(merged)
    }

    /// Writes one summary of `logs`, from chat `chat` on `day`, and marks them merged into it.
    async fn summarize_logs(
        &self,
        generator: Generator<'_>,
        chat: Uuid,
        day: NaiveDate,
        logs: &[MemoryRow],
    ) -> Result<()> {
        let zone = self.zone().await;
        let lines: Vec<String> = logs
            .iter()
            .map(|row| format!("{} {}", local_hour(row.at, zone), clip(&row.content, 300)))
            .collect();
        let asking = generator.text(LOG_MERGE_SYSTEM, log_merge_prompt(day, &lines));
        let answer = as_agent(AgentName::LogMerger, asking).await?;
        let summary = clip(answer.trim().trim_matches('"').trim(), MAX_SUMMARY_CHARS);

        if summary.is_empty() {
            bail!("empty summary");
        }

        let at = logs.iter().map(|row| row.at).max().unwrap_or_else(Utc::now);
        let mut refs = Vec::new();
        for row in logs {
            refs = merge_refs(&refs, &row.refs);
        }
        let id = self
            .add_memory(Fact {
                content: &summary,
                category: None,
                source: MemorySource::Learned {},
                valid: None,
                origin: Some(Origin {
                    reference: chat.to_string(),
                    quote: None,
                }),
                scope: Some(Scope::User),
                at: Some(at),
                kind: Some(MemoryKind::Summary),
                refs,
            })
            .await?;

        for row in logs {
            self.store.set_merged(&self.key, &row.id, &id).await?;
        }

        self.note(
            AgentName::LogMerger,
            AgentAction::LogsMerged,
            Some(chat),
            Some(&summary),
        )
        .await;

        Ok(())
    }
}

/// When `row` was last changed, which for a log is when the keeper stored it.
fn changed_at(row: &MemoryRow) -> Option<DateTime<Utc>> {
    chrono::NaiveDateTime::parse_from_str(&row.updated_at, "%Y-%m-%d %H:%M:%S")
        .ok()
        .map(|time| time.and_utc())
}
