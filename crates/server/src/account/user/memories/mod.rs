//! One user's memories.

use super::User;
use crate::agent::metering::as_agent;
use crate::protocol::AgentName;
use crate::{
    memory::memories::embeddings::Cut,
    memory::memories::{
        Change, Exchange, Hit, LEARN_RULES, LearnKind, LearnOp, Learned, READING_LEARN_TIMEOUT,
        Reading, Remembered, Signal, asks_about_past, clip, crowded_scopes, hit, parse_learn_ops,
        reading_prompt, settle,
    },
    memory::starters::Generator,
    protocol::{EmbeddingSettings, MemorySource},
    store::{
        Candidates, Fact, MemoryKind, MemoryRef, MemoryRow, Moved, Origin, Scope, Scored,
        Superseded, time_text,
    },
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use flashmind::memory::search::rrf_fuse;
use std::{collections::HashMap, time::Instant};
use uuid::Uuid;

mod improvements;
pub(crate) use improvements::{IndexQueue, compaction_change_count};
mod logs;
mod observations;
pub(crate) use logs::Merge;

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

        let sensitivity = self.recall_sensitivity().await?;
        let model = self
            .store
            .memory_space(&self.key)
            .await?
            .map_or_else(|| self.store.default_embedding_model(), |space| space.model);
        let (Some(floor), Some(word_floor)) = (
            model.recall_score(sensitivity),
            model.keyword_recall_score(sensitivity),
        ) else {
            return Ok(Vec::new());
        };
        let with_context = recall.with_context.trim();
        let today = self.today().await;
        let zone = self.zone().await;
        let alone = self
            .store
            .similar_memories(&self.key, message, floor, CANDIDATES);
        let in_context = async {
            match with_context != message && !with_context.is_empty() {
                true => {
                    self.store
                        .similar_memories(&self.key, with_context, floor, CANDIDATES)
                        .await
                }
                false => Ok((None, Vec::new())),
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
        let ((query, alone), (context_query, in_context), mut words, between) =
            tokio::try_join!(alone, in_context, words, between)?;

        // Each memory by meaning keeps the better of its two scores.
        let mut close: Vec<Scored> = Vec::new();

        for found in alone.into_iter().chain(in_context) {
            match close.iter_mut().find(|known| known.row.id == found.row.id) {
                Some(known) => known.score = known.score.max(found.score),
                None => close.push(found),
            }
        }

        // When vector embeddings are active, require rare-word keyword hits to clear
        // the keyword vector floor so accidental common-word overlaps are dropped.
        let mut word_scores = HashMap::new();

        if let Some(query) = &query {
            let unscored: Vec<String> = words
                .iter()
                .filter(|row| !close.iter().any(|found| found.row.id == row.id))
                .map(|row| row.id.clone())
                .collect();
            word_scores = self
                .store
                .vector_scores(&self.key, query, &unscored)
                .await?;

            if let Some(context_query) = &context_query {
                for (id, score) in self
                    .store
                    .vector_scores(&self.key, context_query, &unscored)
                    .await?
                {
                    word_scores
                        .entry(id)
                        .and_modify(|best| *best = best.max(score))
                        .or_insert(score);
                }
            }

            words.retain(|row| {
                close
                    .iter()
                    .find(|found| found.row.id == row.id)
                    .map(|found| found.score)
                    .or_else(|| word_scores.get(&row.id).copied())
                    .is_some_and(|score| score >= word_floor)
            });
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
                .map(|found| found.score)
                .or_else(|| word_scores.get(id).copied())
                .unwrap_or(floor)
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

        // Follow at most two specific entity links from the strongest direct matches,
        // keeping only neighbors that also clear the recall floor.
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
                            floor,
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
