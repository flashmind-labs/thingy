//! One user's memories.

use super::User;
use crate::agent::metering::as_agent;
use crate::protocol::{AgentAction, AgentName};
use crate::{
    memory::memories::embeddings::Cut,
    memory::memories::{
        CLOSEST_PER_SEED, CURATE_MAX_TOKENS, CURATE_TIMEOUT, CURATED_SEEDS, Change, CurateOp,
        Exchange, Hit, LEARN_RULES, LearnKind, LearnOp, Learned, MAX_CURATED, MAX_SCOPES_PER_SWEEP,
        READING_LEARN_TIMEOUT, Reading, Remembered, Signal, Step, asks_about_past, clip, core_ids,
        crowded_scopes, curate_prompt, curate_system, curation_needs, current, hit, parse_curation,
        parse_learn_ops, plan_curation, reading_prompt, settle,
    },
    memory::starters::{Generator, background_paused},
    protocol::{EmbeddingSettings, MemorySource},
    store::{
        Candidates, Fact, MemoryKind, MemoryRef, MemoryRow, Moved, Origin, Pick, Scope, Scored,
        Superseded, merge_refs, time_text,
    },
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use flashmind::memory::search::rrf_fuse;
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};
use uuid::Uuid;

mod improvements;
pub(crate) use improvements::IndexQueue;
mod logs;
mod observations;
pub(crate) use logs::{Merge, Merged};

/// Where a learned memory came from and what records it points to.
struct LearnProvenance<'a> {
    source: MemorySource,
    origin: Origin,
    refs: &'a [MemoryRef],
    /// When what it says was written; `None` for now.
    at: Option<DateTime<Utc>>,
}

/// What automatic recall looks for, in which chat.
pub(crate) struct Recall<'a> {
    /// What the user wrote.
    pub(crate) message: &'a str,
    /// The message with the last exchange, which gives a short follow-up its subject.
    pub(crate) with_context: &'a str,
    /// The span of time the message names.
    pub(crate) span: Option<(DateTime<Utc>, DateTime<Utc>)>,
    /// No chat for a draft preview.
    pub(crate) chat: Option<Uuid>,
    /// When the chat was last compacted; `None` when it never was.
    pub(crate) compacted: Option<DateTime<Utc>>,
}

impl Recall<'_> {
    /// Whether the chat still shows what `row` says: it was learned in this chat after its last
    /// compaction, so the transcript holds it.
    fn echoes(&self, row: &MemoryRow) -> bool {
        let Some(chat) = self.chat else {
            return false;
        };

        let from_here = row
            .origin
            .as_ref()
            .and_then(|origin| origin.chat(row.source))
            == Some(chat);
        from_here
            && self
                .compacted
                .is_none_or(|compacted| row.updated_at.as_str() >= time_text(compacted).as_str())
    }
}

impl User {
    /// Memories for prompt context, the score being 1 - L2 distance / 2 over unit vectors: the
    /// closest by meaning above the model's floor and those sharing a rare word with the message,
    /// fused by rank. Logs and what the chat itself still shows are left out. With a `span` the
    /// message named, what happened then and also matches leads, and a few more from then follow
    /// when the message asks about the past.
    pub(crate) async fn prompt_memories(&self, recall: &Recall<'_>) -> Result<Vec<Scored>> {
        /// How many memories by meaning or word one turn adds at most.
        const TOP: usize = 6;
        const CANDIDATES: usize = 32;
        const KEYWORD_CANDIDATES: usize = 10;
        /// Memories from a named span read, before the cap.
        const SPAN_CANDIDATES: usize = 40;
        /// Most memories from the span that match nothing in the message.
        const SPAN_ONLY: usize = 3;
        /// The score a memory from the span gets when the message does not match it.
        const SPAN_SCORE: f32 = 0.5;
        /// RRF's constant, as commonly used.
        const RRF_K: f32 = 60.0;
        /// How much of the message is embedded, and searched for words.
        const MESSAGE_CHARS: usize = 4000;
        const KEYWORD_CHARS: usize = 500;
        let message = clip(recall.message.trim(), MESSAGE_CHARS);
        let message = message.as_str();
        let keywords = clip(message, KEYWORD_CHARS);

        if message.is_empty() {
            return Ok(Vec::new());
        }

        let model = self
            .store
            .memory_space(&self.key)
            .await?
            .map_or_else(|| self.store.default_embedding_model(), |space| space.model);
        let floor = model.score(Cut::Recall);
        let with_context = recall.with_context.trim();
        let today = self.today().await;
        let zone = self.zone().await;
        let alone = async {
            let Some(query) = self.store.recall_vector(&self.key, message).await? else {
                return Ok::<_, anyhow::Error>((None, Vec::new()));
            };
            let hits = self
                .store
                .ranked_memories(
                    &self.key,
                    &query,
                    Candidates::Direct(Cut::Recall),
                    CANDIDATES,
                )
                .await?;
            Ok::<_, anyhow::Error>((Some(query), hits))
        };
        let in_context = async {
            match with_context != message && !with_context.is_empty() {
                true => {
                    self.store
                        .similar_memories(&self.key, with_context, Cut::Recall, CANDIDATES)
                        .await
                }
                false => Ok(Vec::new()),
            }
        };
        let words = self
            .store
            .keyword_memories(&self.key, &keywords, KEYWORD_CANDIDATES);
        let between = async {
            match recall.span {
                Some((from, to)) => {
                    self.store
                        .memories_between(&self.key, from, to, zone, SPAN_CANDIDATES)
                        .await
                }
                None => Ok(Vec::new()),
            }
        };
        let ((query, alone), in_context, words, between) =
            tokio::try_join!(alone, in_context, words, between)?;

        // Each memory by meaning keeps the better of its two scores.
        let mut close: Vec<Scored> = Vec::new();

        for found in alone.into_iter().chain(in_context) {
            match close.iter_mut().find(|known| known.row.id == found.row.id) {
                Some(known) => known.score = known.score.max(found.score),
                None => close.push(found),
            }
        }

        close.sort_by(|a, b| b.score.total_cmp(&a.score));
        let shown = |row: &MemoryRow| {
            !row.valid.ended(today)
                && row.valid.from.is_none_or(|from| from <= today)
                && !recall.echoes(row)
        };
        let recalled =
            |row: &MemoryRow| shown(row) && !row.kind.is_log() && row.merged_into.is_none();
        let by_meaning: Vec<&str> = close
            .iter()
            .filter(|found| recalled(&found.row))
            .map(|found| found.row.id.as_str())
            .collect();
        let by_word: Vec<&str> = words
            .iter()
            .filter(|row| recalled(row))
            .map(|row| row.id.as_str())
            .collect();
        let fused: Vec<String> = rrf_fuse(&[by_meaning, by_word], RRF_K)
            .into_iter()
            .take(TOP)
            .map(|(id, _)| id)
            .collect();
        let score = |id: &str| {
            close
                .iter()
                .find(|found| found.row.id == id)
                .map_or(floor, |found| found.score)
        };
        let matched = |id: &str| {
            fused.iter().any(|fused| fused == id)
                || close.iter().any(|found| found.row.id == id)
                || words.iter().any(|row| row.id == id)
        };

        // What happened then and also matches leads, ended or not and logs included.
        let mut then = Vec::new();
        let mut then_only = Vec::new();

        // A merged log's summary stands for it.
        for row in between
            .into_iter()
            .filter(|row| !recall.echoes(row) && row.merged_into.is_none())
        {
            match matched(&row.id) {
                true => then.push(Scored {
                    score: score(&row.id),
                    model,
                    row,
                }),
                false => then_only.push(Scored {
                    score: SPAN_SCORE,
                    model,
                    row,
                }),
            }
        }

        then.sort_by(|a, b| b.score.total_cmp(&a.score));
        let rows: HashMap<&str, &MemoryRow> = close
            .iter()
            .map(|found| (found.row.id.as_str(), &found.row))
            .chain(words.iter().map(|row| (row.id.as_str(), row)))
            .collect();
        let mut ranked = then;

        for id in &fused {
            if ranked.iter().any(|found| found.row.id == *id) {
                continue;
            }

            if let Some(row) = rows.get(id.as_str()) {
                ranked.push(Scored {
                    row: (*row).clone(),
                    score: score(id),
                    model,
                });
            }
        }

        // The rest of then only when the message asks about the past, newest first.
        if asks_about_past(message) {
            ranked.extend(then_only.into_iter().take(SPAN_ONLY));
        }

        // Follow at most two links from the strongest direct matches. Only facts
        // we can actually show may lead on to another fact.
        let mut seeds: Vec<_> = fused.into_iter().take(2).collect();
        let mut seen: Vec<_> = ranked.iter().map(|hit| hit.row.id.clone()).collect();

        if let Some(query) = &query {
            for _ in 0..2 {
                if seeds.is_empty() {
                    break;
                }

                let neighbors = self
                    .store
                    .ranked_memories(
                        &self.key,
                        query,
                        Candidates::Related {
                            seeds: &seeds,
                            seen: &seen,
                        },
                        CANDIDATES,
                    )
                    .await?;
                seeds.clear();

                for hit in neighbors
                    .into_iter()
                    .filter(|hit| recalled(&hit.row))
                    .take(2)
                {
                    seeds.push(hit.row.id.clone());
                    seen.push(hit.row.id.clone());
                    ranked.push(hit);
                }
            }
        }

        Ok(ranked)
    }

    /// Memories that still hold, ranked against `query`; an empty query lists the newest.
    pub async fn search_memories(
        &self,
        query: &str,
        category: Option<&str>,
        scope: Option<&Scope>,
        limit: usize,
    ) -> Result<Vec<Hit>> {
        self.find_memories(query, category, scope, limit, false)
            .await
    }

    /// [`Self::search_memories`] that also finds what is over, after what still holds. An empty
    /// query lists only what holds.
    pub(crate) async fn search_all_memories(
        &self,
        query: &str,
        category: Option<&str>,
        scope: Option<&Scope>,
        limit: usize,
    ) -> Result<Vec<Hit>> {
        let mut hits = self
            .find_memories(query, category, scope, limit, true)
            .await?;
        let today = self.today().await;
        // Stable, so each part stays best first.
        hits.sort_by_key(|hit| hit.valid.ended(today));
        Ok(hits)
    }

    async fn find_memories(
        &self,
        query: &str,
        category: Option<&str>,
        scope: Option<&Scope>,
        limit: usize,
        ended: bool,
    ) -> Result<Vec<Hit>> {
        let query = query.trim();
        let today = self.today().await;
        let holds = |row: &MemoryRow| !row.valid.ended(today);

        if query.is_empty() {
            return Ok(self
                .store
                .newest_memories(&self.key, today, category, scope, limit)
                .await?
                .into_iter()
                .map(hit)
                .collect());
        }
        // Ended memories still in the store are dropped after the search.
        let found = self
            .store
            .search_memories(&self.key, query, category, scope, limit * 2)
            .await?;
        for crowded in crowded_scopes(&found) {
            self.note_signal(&crowded, Signal::Crowded).await;
        }

        Ok(found
            .into_iter()
            .filter(|found| {
                found.score >= found.model.score(Cut::Recallable) && (ended || holds(&found.row))
            })
            .take(limit)
            .map(|found| hit(found.row))
            .collect())
    }

    /// Stores a fact, reusing identical text in its scope; similarity only signals curation.
    pub async fn remember(&self, fact: Fact<'_>) -> Result<Remembered> {
        let scope = fact.scope.clone().unwrap_or_default();
        let closest = self
            .store
            .closest_memory(&self.key, fact.content, &scope, Cut::Near)
            .await?;
        let close = closest.is_some();
        if let Some(found) = closest.filter(|found| {
            found.score >= found.model.score(Cut::Duplicate)
                && found
                    .row
                    .content
                    .trim()
                    .eq_ignore_ascii_case(fact.content.trim())
                && found.row.valid == fact.valid.unwrap_or_default()
        }) {
            // The new text replaces the old one whole, days included.
            let replacement = Fact {
                valid: Some(fact.valid.unwrap_or_default()),
                ..fact.clone()
            };

            if self.replace_memory(&found.row.id, replacement).await? {
                return Ok(Remembered {
                    id: found.row.id,
                    replaced: true,
                });
            }
            // Deleted meanwhile: add it instead.
        }
        let id = self.add_memory(fact).await?;

        if close {
            self.note_signal(&scope, Signal::Close).await;
        }

        Ok(Remembered {
            id,
            replaced: false,
        })
    }

    /// A memory that already states `fact`: nearly the same words in its scope, still holding,
    /// and ending on the same day, so a changed plan is not taken for a known one.
    pub(crate) async fn known_memory(&self, fact: &Fact<'_>) -> Result<Option<MemoryRow>> {
        let today = self.today().await;
        let valid = fact.valid.unwrap_or_default();
        let close = self
            .store
            .close_memories(
                &self.key,
                fact.content,
                &fact.scope.clone().unwrap_or_default(),
                Cut::Duplicate,
            )
            .await?;
        Ok(close
            .into_iter()
            .map(|found| found.row)
            .find(|row| !row.valid.ended(today) && row.valid.until == valid.until))
    }

    /// Memories about the user that still hold and score at least `cut` against `text`, closest first.
    pub(crate) async fn close_memories(
        &self,
        text: &str,
        cut: Cut,
        limit: usize,
    ) -> Result<Vec<Hit>> {
        let today = self.today().await;
        Ok(self
            .store
            .close_memories(&self.key, text, &Scope::User, cut)
            .await?
            .into_iter()
            .filter(|found| !found.row.valid.ended(today))
            .take(limit)
            .map(|found| hit(found.row))
            .collect())
    }

    /// `update_memory` that keeps what the memory said before as history.
    pub(crate) async fn replace_memory(&self, id: &str, fact: Fact<'_>) -> Result<bool> {
        self.replace_memory_because(id, fact, None).await
    }

    /// `replace_memory` that keeps why the memory changed with what it said before.
    pub(crate) async fn replace_memory_because(
        &self,
        id: &str,
        fact: Fact<'_>,
        reason: Option<&str>,
    ) -> Result<bool> {
        let fact = Fact {
            category: self.category_of(&fact).await,
            ..fact
        };
        let replaced = self
            .store
            .replace_memory(&self.key, id, fact, reason)
            .await?;
        self.queue_indexing(id);
        Ok(replaced)
    }

    /// Marks the memory `id` no longer true, keeping it as history with `reason`; returns whether it existed.
    pub(crate) async fn retract_memory(&self, id: &str, reason: &str) -> Result<bool> {
        self.store.retract_memory(&self.key, id, reason).await
    }

    /// Memories that happened in `from..to`, or hold then, newest first, ended ones included.
    pub(crate) async fn memories_between(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<Hit>> {
        Ok(self
            .store
            .memories_between(&self.key, from, to, self.zone().await, limit)
            .await?
            .into_iter()
            .map(hit)
            .collect())
    }

    /// The memories among `ids` that still exist.
    pub(crate) async fn memories_by_ids(&self, ids: &[String]) -> Result<Vec<MemoryRow>> {
        self.store.memories_by_ids(&self.key, ids).await
    }

    /// The earlier versions of the memory `id`, newest first.
    pub async fn memory_history(&self, id: &str) -> Result<Vec<Superseded>> {
        self.store.memory_history(&self.key, id).await
    }

    /// Every earlier version and forgotten memory, newest first.
    pub async fn all_memory_history(&self) -> Result<Vec<Superseded>> {
        self.store.all_memory_history(&self.key).await
    }

    /// Counts a curation signal; a failure only delays curation, so it is logged.
    async fn note_signal(&self, scope: &Scope, signal: Signal) {
        if let Err(error) = self.store.note_signal(&self.key, scope, signal).await {
            log::warn!("unable to note a memory signal: {error}; user={self}");
        }
    }

    /// The memories closest to the latest exchange and those from the hours it names, so a known fact is not stored again.
    pub async fn related_memories(&self, exchange: &Exchange) -> Result<Vec<Hit>> {
        let query = format!(
            "{}\n{}",
            exchange.latest.message,
            clip(&exchange.latest.reply, 300)
        );
        self.memories_related_to(&query).await
    }

    /// The memories closest to `text`, such as the new part of a chat.
    pub async fn memories_related_to(&self, text: &str) -> Result<Vec<Hit>> {
        self.search_memories(&clip(text, 2000), None, None, 15)
            .await
    }

    /// Updates memory from an email or a Slack conversation and returns the changes; failures are logged.
    pub async fn learn_reading(&self, generator: Generator<'_>, reading: &Reading) -> Vec<Learned> {
        let started = Instant::now();
        let attempt = async {
            let mut known = self
                .search_memories(&reading.query, None, Some(&Scope::User), 15)
                .await?;
            // A text search would miss the user's name or family, so those always come along.
            for category in ["identity", "people"] {
                for hit in self
                    .search_memories("", Some(category), Some(&Scope::User), 15)
                    .await?
                {
                    if !known.iter().any(|k| k.id == hit.id) {
                        known.push(hit);
                    }
                }
            }

            let system = format!("{}\n{LEARN_RULES}", reading.kind.intro());
            let asking = generator.text(&system, reading_prompt(&known, reading));
            let answer = as_agent(AgentName::FeedLearner, asking).await?;
            let ops = parse_learn_ops(&answer)?;
            anyhow::Ok(
                self.apply_all(
                    &known,
                    ops,
                    reading.kind.source(),
                    &reading.id,
                    &reading.refs,
                    Some(reading.at),
                    &|_| None,
                )
                .await,
            )
        };
        let learned = settle(
            self.id(),
            tokio::time::timeout(READING_LEARN_TIMEOUT, attempt).await,
        );
        self.note_learned(AgentName::FeedLearner, None, &learned)
            .await;
        log::debug!(
            "memory {} learning took {:.1}s; id={}",
            reading.kind.source().as_ref(),
            started.elapsed().as_secs_f32(),
            reading.id
        );
        learned
    }

    /// Applies the learner's `ops`, filing them in one Jev request; a failed op leaves the others.
    /// A `None` scope keeps an updated memory's scope and makes a new one about the user. `at` is
    /// when what they teach was written, `None` for now.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn apply_all(
        &self,
        known: &[Hit],
        ops: Vec<LearnOp>,
        source: MemorySource,
        reference: &str,
        refs: &[MemoryRef],
        at: Option<DateTime<Utc>>,
        scope: &(dyn Fn(&LearnOp) -> Option<Scope> + Sync),
    ) -> Vec<Learned> {
        let facts: Vec<&str> = ops.iter().filter_map(LearnOp::fact).collect();
        let mut filed = self.file_each(&facts).await.into_iter();
        let mut learned = Vec::new();

        for op in ops {
            let category = if op.fact().is_some() {
                filed.next().flatten()
            } else {
                None
            };
            let provenance = LearnProvenance {
                source,
                origin: op.origin(reference),
                refs,
                at,
            };
            let scope = scope(&op);

            match self
                .apply_learned(known, op, provenance, category, scope)
                .await
            {
                Ok(change) => learned.extend(change),
                Err(error) => log::warn!("memories: unable to learn: {error:#}; user={self}"),
            }
        }

        learned
    }

    /// `category` files the fact; `None` leaves it to Jev.
    async fn apply_learned(
        &self,
        known: &[Hit],
        op: LearnOp,
        provenance: LearnProvenance<'_>,
        category: Option<&str>,
        scope: Option<Scope>,
    ) -> Result<Option<Learned>> {
        let shown = op
            .id
            .as_deref()
            .and_then(|id| known.iter().find(|h| h.id == id));
        if op.op == LearnKind::Forget {
            // Only what the extractor was shown can be forgotten.
            let Some(hit) = shown else {
                return Ok(None);
            };
            let forgotten = self.forget(&hit.id).await?;
            return Ok(forgotten.then(|| Learned {
                change: Change::Forgotten,
                id: hit.id.clone(),
                content: hit.content.clone(),
            }));
        }

        let Some(content) = op.fact() else {
            return Ok(None);
        };
        let valid = op.validity();
        let fact = Fact {
            content,
            category,
            source: provenance.source,
            valid,
            origin: Some(provenance.origin),
            scope,
            at: provenance.at,
            // An update without days keeps the kind it has.
            kind: valid
                .map(|valid| MemoryKind::Fact.on(&valid))
                .filter(|kind| *kind != MemoryKind::Fact),
            refs: provenance.refs.to_vec(),
        };
        // An update of a memory it was not shown is a new fact.
        if let Some(hit) = shown
            && self.replace_memory(&hit.id, fact.clone()).await?
        {
            return Ok(Some(Learned {
                change: Change::Updated,
                id: hit.id.clone(),
                content: content.to_owned(),
            }));
        }

        let fact = Fact {
            valid: Some(fact.valid.unwrap_or_default()),
            ..fact
        };

        // Mail and Slack repeat what is known in other words, such as an address.
        if self.known_memory(&fact).await?.is_some() {
            return Ok(None);
        }

        let remembered = self.remember(fact).await?;
        Ok(Some(Learned {
            change: if remembered.replaced {
                Change::Updated
            } else {
                Change::Stored
            },
            id: remembered.id,
            content: content.to_owned(),
        }))
    }

    /// The memories curation tidies: records of what happened and plans that are over stay as
    /// they are.
    async fn curated_rows(&self) -> Result<Vec<MemoryRow>> {
        let today = self.today().await;
        Ok(self
            .picked_memories(Pick::Curated)
            .await?
            .into_iter()
            .filter(|row| !(row.kind == MemoryKind::Plan && row.valid.ended(today)))
            .collect())
    }

    /// The part of `rows`, all in one scope, that one pass reads: every one when they fit, else
    /// the profile, then those waiting longest for curation beside the ones closest to them.
    async fn curation_batch(&self, rows: Vec<MemoryRow>) -> Result<Vec<MemoryRow>> {
        if rows.len() <= MAX_CURATED {
            return Ok(rows);
        }

        let checks = self.store.memory_checks(&self.key).await?;
        let waiting = waiting_longest(&rows, &checks);
        let seeds = &waiting[..waiting.len().min(CURATED_SEEDS)];
        let all: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        let close = self
            .store
            .closest_among(&self.key, seeds, &all, CLOSEST_PER_SEED)
            .await?;

        // The pass picks the profile among what it reads, so it must see what is in it now.
        let core = rows
            .iter()
            .filter(|row| row.core)
            .map(|row| row.id.as_str());
        let mut batch: HashSet<&str> = HashSet::new();

        for id in core
            .chain(seeds.iter().copied())
            .chain(close.iter().map(String::as_str))
            .chain(waiting.iter().copied())
        {
            if batch.len() == MAX_CURATED {
                break;
            }

            batch.insert(id);
        }

        let batch: HashSet<String> = batch.into_iter().map(str::to_owned).collect();
        Ok(rows
            .into_iter()
            .filter(|row| batch.contains(&row.id))
            .collect())
    }

    /// Curates one scope, or the part of a big one that waited longest, keeping what it replaces
    /// as history; returns how many changed.
    pub async fn curate_scope(&self, generator: Generator<'_>, scope: &Scope) -> Result<usize> {
        let rows: Vec<MemoryRow> = self
            .curated_rows()
            .await?
            .into_iter()
            .filter(|row| row.scope == *scope)
            .collect();
        let rows = self.curation_batch(rows).await?;
        let ids: Vec<String> = rows.iter().map(|row| row.id.clone()).collect();
        let curated = self.curate_rows(generator, scope, rows, Pass::Full).await;

        // After a failure too, so memories the model fails on do not hold back the rest.
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        self.store.mark_checked(&self.key, &ids).await?;
        curated
    }

    /// Curates every existing memory once, in batches of one category so duplicates meet,
    /// then picks the profile; returns how many changed.
    pub(crate) async fn tidy_memories(&self, generator: Generator<'_>) -> Result<usize> {
        let rows = self.curated_rows().await?;
        let mut groups: HashMap<(Scope, String), Vec<MemoryRow>> = HashMap::new();

        for row in rows {
            groups
                .entry((row.scope.clone(), row.category.clone()))
                .or_default()
                .push(row);
        }

        // Facts that hold now go in every batch about the user, so the general ones they
        // contradict, filed elsewhere, can be superseded by them.
        let today = self.today().await;
        let now: Vec<MemoryRow> = groups
            .iter()
            .filter(|((scope, _), _)| *scope == Scope::User)
            .flat_map(|(_, rows)| rows)
            .filter(|row| current(&row.valid, today))
            .cloned()
            .collect();
        let mut changed = 0;

        for ((scope, _), rows) in groups {
            for batch in rows.chunks(MAX_CURATED) {
                let ids: Vec<&str> = batch.iter().map(|row| row.id.as_str()).collect();
                let mut batch = batch.to_vec();

                if scope == Scope::User {
                    let extra: Vec<MemoryRow> = now
                        .iter()
                        .filter(|row| !batch.iter().any(|known| known.id == row.id))
                        .cloned()
                        .collect();
                    batch.extend(extra);
                }

                changed += self
                    .curate_rows(generator, &scope, batch, Pass::Tidy)
                    .await?;
                self.store.mark_checked(&self.key, &ids).await?;
            }
        }

        changed += self.curate_scope(generator, &Scope::User).await?;
        Ok(changed)
    }

    /// Reviews every existing memory in bounded batches, applying only splits.
    pub(crate) async fn split_existing_memories(&self, generator: Generator<'_>) -> Result<usize> {
        let rows = self.curated_rows().await?;
        let mut scopes: HashMap<Scope, Vec<MemoryRow>> = HashMap::new();

        for row in rows {
            scopes.entry(row.scope.clone()).or_default().push(row);
        }

        let mut changed = 0;

        for (scope, rows) in scopes {
            for batch in rows.chunks(20) {
                changed += self
                    .curate_rows(generator, &scope, batch.to_vec(), Pass::SplitOnly)
                    .await?;
            }
        }

        Ok(changed)
    }

    async fn curate_rows(
        &self,
        generator: Generator<'_>,
        scope: &Scope,
        rows: Vec<MemoryRow>,
        pass: Pass,
    ) -> Result<usize> {
        let split_only = pass == Pass::SplitOnly;

        if rows.is_empty() {
            return Ok(0);
        }

        let today = self.today().await;
        let mut system = curate_system(scope);

        if split_only {
            system.push_str(" This pass only splits memories. Return only split operations, or an empty ops list. Do not merge, update, supersede or forget anything.");
        }

        if pass == Pass::Tidy {
            system.push_str(" This pass reads one part of the memories and leaves the profile alone: leave out \"core\".");
        }

        let attempt = || async {
            let prompt = curate_prompt(&rows, today);
            let answer = tokio::time::timeout(
                CURATE_TIMEOUT,
                generator.text_up_to(&system, prompt, CURATE_MAX_TOKENS),
            )
            .await
            .map_err(|_| anyhow::anyhow!("curation timed out"))??;
            parse_curation(&answer)
        };
        // An empty, cut off or unreadable answer is asked for once more.
        let asking = async {
            match attempt().await {
                Ok(curation) => Ok(curation),
                Err(error) => {
                    log::info!("memory curation retried: {error}; user={self}");
                    attempt().await
                }
            }
        };
        let curation = as_agent(AgentName::MemoryCuration, asking).await?;
        let by_id: HashMap<&str, &MemoryRow> = rows.iter().map(|r| (r.id.as_str(), r)).collect();
        let ops = curation
            .ops
            .into_iter()
            .filter(|op| !split_only || matches!(op, CurateOp::Split { .. }))
            .collect();
        let plan = plan_curation(ops, &by_id, today);
        let core = curation
            .core
            .filter(|_| pass == Pass::Full && *scope == Scope::User)
            .map(|core| core_ids(core, &plan, &by_id));
        let mut changed = 0;

        for step in plan {
            match step {
                Step::Split { id, contents } => {
                    let Some(row) = by_id.get(id.as_str()) else {
                        continue;
                    };
                    // A combined quote may hold facts the user later deletes separately.
                    let origin = row.origin.as_ref().map(|origin| Origin {
                        reference: origin.reference.clone(),
                        quote: None,
                    });
                    // Save the new facts first, so an interrupted split keeps the original.
                    for content in contents.iter().skip(1) {
                        let added = self
                            .store
                            .add_memory(
                                &self.key,
                                Fact {
                                    content,
                                    category: Some(&row.category),
                                    source: row.source,
                                    valid: Some(row.valid),
                                    origin: origin.clone(),
                                    scope: Some(row.scope.clone()),
                                    at: Some(row.at),
                                    kind: Some(row.kind),
                                    refs: row.refs.clone(),
                                },
                            )
                            .await?;
                        self.queue_indexing(&added);
                        changed += 1;
                    }

                    let fact = Fact {
                        content: &contents[0],
                        category: Some(&row.category),
                        source: row.source,
                        valid: Some(row.valid),
                        origin,
                        scope: Some(row.scope.clone()),
                        at: None,
                        kind: None,
                        refs: row.refs.clone(),
                    };
                    // No combined history, so deleting one split fact leaves no trace of it.
                    changed += usize::from(self.store.update_memory(&self.key, &id, fact).await?);
                    self.queue_indexing(&id);
                }
                // Kept as history, so curation never loses what Thingy knew.
                Step::Forget(id) => {
                    changed += usize::from(self.retract_memory(&id, "tidied away").await?);
                }
                Step::Supersede { id, by } => {
                    changed += usize::from(self.store.retire_memory(&self.key, &id, &by).await?);
                }
                Step::Rewrite { keep, fact, drop } => {
                    let mut combined_refs = Vec::new();
                    for id in &drop {
                        if let Some(dropped) = by_id.get(id.as_str()) {
                            if let Some(origin_ref) = dropped
                                .origin
                                .as_ref()
                                .and_then(|o| o.to_memory_ref(dropped.source))
                            {
                                combined_refs = merge_refs(&combined_refs, &[origin_ref]);
                            }
                            combined_refs = merge_refs(&combined_refs, &dropped.refs);
                        }
                    }

                    let fact = Fact {
                        content: &fact.content,
                        category: None,
                        source: fact.source,
                        valid: fact.valid,
                        origin: None,
                        scope: None,
                        at: None,
                        kind: None,
                        refs: combined_refs,
                    };

                    if !self.replace_memory(&keep, fact).await? {
                        continue;
                    }
                    changed += 1;

                    for id in drop {
                        changed +=
                            usize::from(self.store.retire_memory(&self.key, &id, &keep).await?);
                    }
                }
            }
        }
        // Only the memories curation read move in or out of the profile.
        if let Some(core) = core {
            for row in rows.iter().filter(|row| row.core != core.contains(&row.id)) {
                changed += usize::from(self.store.set_core(&self.key, &row.id, !row.core).await?);
            }
        }

        if changed > 0 {
            let detail = format!("{changed} changed");
            self.note(
                AgentName::MemoryCuration,
                AgentAction::MemoriesCurated,
                None,
                Some(&detail),
            )
            .await;
        }

        Ok(changed)
    }

    /// Curates the scopes that need it, a few per call.
    pub(crate) async fn curate_if_needed(&self, generator: Generator<'_>) {
        if background_paused() {
            return;
        }

        let read = tokio::try_join!(self.curated_rows(), self.store.curation_states(&self.key));
        let (rows, states) = match read {
            Ok(read) => read,
            Err(error) => {
                log::warn!("unable to check memory curation: {error}; user={self}");
                return;
            }
        };
        let needs = curation_needs(&rows, &states, Utc::now().naive_utc());
        let needs = &needs[..needs.len().min(MAX_SCOPES_PER_SWEEP)];

        for need in needs {
            let (kind, why) = (need.scope.kind(), need.need.as_ref());

            match self.curate_scope(generator, &need.scope).await {
                Ok(changed) => {
                    log::info!(
                        "memory curation ({why}) changed {changed}; scope={kind} user={self}"
                    )
                }
                Err(error) => {
                    log::info!("memory curation ({why}) skipped: {error}; scope={kind} user={self}")
                }
            }
        }

        if needs.is_empty() {
            return;
        }
        // Marked even after a failure, so a bad answer does not come back every sweep.
        let rows = match self.curated_rows().await {
            Ok(rows) => rows,
            Err(error) => {
                log::warn!("unable to mark memories curated: {error}; user={self}");
                return;
            }
        };

        for need in needs {
            let size = rows.iter().filter(|row| row.scope == need.scope).count();
            let counted = states.get(&need.scope).cloned().unwrap_or_default();

            if let Err(error) = self
                .store
                .mark_curated(&self.key, &need.scope, size, &counted)
                .await
            {
                log::warn!("unable to mark memories curated: {error}; user={self}");
            }
        }
    }
}

/// The embedding model the user's memories are in, and moving them to another.
impl User {
    /// The models the user can pick, their pick and how a move is going.
    pub async fn embedding_settings(&self) -> Result<EmbeddingSettings> {
        self.store.embedding_settings(&self.key).await
    }

    /// Picks the model, `None` for the server's default, and starts moving the memories to it.
    pub async fn set_embedding_model(&self, model: Option<&str>) -> Result<()> {
        self.store.set_embedding_model(&self.key, model).await
    }

    /// Starts a failed move again.
    pub async fn retry_embedding_move(&self) -> Result<()> {
        self.store.retry_embedding_move(&self.key).await
    }

    /// Moves the memories to the model the user wants, or embeds them again in it.
    pub async fn reembed_memories(&self) -> Result<()> {
        self.store.reembed_memories(&self.key).await
    }

    /// Starts a move when the server's default changed under a user who picked none.
    pub(crate) async fn reconcile_memory_space(&self) -> Result<()> {
        self.store.reconcile_space(&self.key).await
    }

    /// Embeds the next `batch` memories of a move, or ends it.
    pub(crate) async fn move_memories(&self, batch: usize) -> Result<Moved> {
        self.store.move_step(&self.key, batch).await
    }

    /// Stops a move until the user retries it.
    pub(crate) async fn fail_memory_move(&self, error: &str) -> Result<()> {
        self.store.fail_move(&self.key, error).await
    }

    /// Embeds up to `batch` memories missing a vector in the model they are in.
    pub(crate) async fn heal_memory_vectors(&self, batch: usize) -> Result<usize> {
        self.store.heal_vectors(&self.key, batch).await
    }
}

/// The ids of `rows` in the order curation should read them: never read or changed since first,
/// newest first as `rows` are, then by how long ago they were read.
fn waiting_longest<'a>(
    rows: &'a [MemoryRow],
    checks: &HashMap<String, DateTime<Utc>>,
) -> Vec<&'a str> {
    let read_at = |row: &MemoryRow| {
        checks
            .get(&row.id)
            .copied()
            .filter(|read| row.changed_at().is_none_or(|changed| changed <= *read))
    };
    let mut waiting: Vec<(Option<DateTime<Utc>>, &str)> = rows
        .iter()
        .map(|row| (read_at(row), row.id.as_str()))
        .collect();
    // Stable, and `None` sorts first.
    waiting.sort_by_key(|(read, _)| *read);
    waiting.into_iter().map(|(_, id)| id).collect()
}

/// What one curation pass over some memories may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pass {
    /// Everything, and the profile when the memories are the user's.
    Full,
    /// Everything but the profile, for a batch that is only part of a scope.
    Tidy,
    /// Only splits.
    SplitOnly,
}
