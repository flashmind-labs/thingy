//! One user's memories.

use super::User;
use crate::agent::metering::as_agent;
use crate::protocol::AgentName;
use crate::{
    memory::memories::embeddings::Cut,
    memory::memories::{
        Change, Exchange, Hit, LEARN_RULES, LearnKind, LearnOp, Learned, READING_LEARN_TIMEOUT,
        Reading, Remembered, clip, hit, parse_learn_ops, reading_prompt, settle,
    },
    memory::starters::Generator,
    protocol::{EmbeddingSettings, MemorySource},
    store::{Fact, MemoryKind, MemoryRef, MemoryRow, Moved, Origin, Scope, Scored, Superseded},
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use std::time::Instant;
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
    /// Whether the chat already has at least one prior exchange before this prompt.
    pub(crate) has_prior_turns: bool,
}

impl User {
    /// Memories for automatic prompt context from the user's active [`crate::memory::provider::MemoryProvider`].
    pub(crate) async fn prompt_memories(&self, recall: &Recall<'_>) -> Result<Vec<Scored>> {
        let provider = self.memory_provider().await?;
        let query = crate::memory::provider::PrefetchQuery {
            message: recall.message,
            with_context: recall.with_context,
            span: recall.span,
            chat: recall.chat,
            compacted: recall.compacted,
            has_prior_turns: recall.has_prior_turns,
            sensitivity: self.recall_sensitivity().await?,
            today: self.today().await,
            zone: self.zone().await,
        };
        provider.prefetch(&query).await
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
        let provider = self.memory_provider().await?;
        provider
            .search(query, category, scope, limit, ended, self.today().await)
            .await
    }

    /// Stores a fact, reusing identical text in its scope on native; delegates to active provider.
    pub async fn remember(&self, fact: Fact<'_>) -> Result<Remembered> {
        let provider = self.memory_provider().await?;
        let caps = provider.capabilities();
        let fact = Fact {
            category: if caps.categories {
                self.category_of(&fact).await
            } else {
                None
            },
            ..fact
        };
        let remembered = provider.remember_fact(fact).await?;
        if caps.entity_graph {
            self.queue_indexing(&remembered.id);
        }

        Ok(remembered)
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
        Ok(self.replace_memory_because(id, fact, None).await?.is_some())
    }

    /// `replace_memory` that keeps why the memory changed with what it said before, and returns
    /// the id the memory has now.
    pub(crate) async fn replace_memory_because(
        &self,
        id: &str,
        fact: Fact<'_>,
        reason: Option<&str>,
    ) -> Result<Option<String>> {
        let provider = self.memory_provider().await?;
        let caps = provider.capabilities();
        let fact = Fact {
            category: if caps.categories {
                self.category_of(&fact).await
            } else {
                None
            },
            ..fact
        };
        let replaced = provider.replace_fact(id, fact, reason).await?;
        if replaced.is_some() && caps.entity_graph {
            self.queue_indexing(id);
        }
        Ok(replaced)
    }

    /// Marks the memory `id` no longer true, keeping it as history with `reason`; returns whether it existed.
    pub(crate) async fn retract_memory(&self, id: &str, reason: &str) -> Result<bool> {
        self.memory_provider().await?.retract_fact(id, reason).await
    }

    /// Memories that happened in `from..to`, or hold then, newest first, ended ones included.
    pub(crate) async fn memories_between(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<Hit>> {
        self.memory_provider()
            .await?
            .memories_between(from, to, self.zone().await, limit)
            .await
    }

    /// The memories among `ids` that still exist.
    pub(crate) async fn memories_by_ids(&self, ids: &[String]) -> Result<Vec<MemoryRow>> {
        self.memory_provider().await?.memories_by_ids(ids).await
    }

    /// The backend's reasoned answer to `question` over the memories.
    pub(crate) async fn reflect(&self, question: &str) -> Result<String> {
        self.memory_provider().await?.reflect(question).await
    }

    /// The earlier versions of the memory `id`, newest first.
    pub async fn memory_history(&self, id: &str) -> Result<Vec<Superseded>> {
        self.memory_provider().await?.memory_history(id).await
    }

    /// Every earlier version and forgotten memory, newest first.
    pub async fn all_memory_history(&self) -> Result<Vec<Superseded>> {
        self.memory_provider().await?.all_memory_history().await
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
        if !self
            .memory_capabilities()
            .await
            .is_ok_and(|cap| cap.native_background_sweeps)
        {
            return Vec::new();
        }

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
        self.memory_provider().await?.embedding_settings().await
    }

    /// Picks the model, `None` for the server's default, and starts moving the memories to it.
    pub async fn set_embedding_model(&self, model: Option<&str>) -> Result<()> {
        self.memory_provider()
            .await?
            .set_embedding_model(model)
            .await
    }

    /// Starts a failed move again.
    pub async fn retry_embedding_move(&self) -> Result<()> {
        self.memory_provider().await?.retry_embedding_move().await
    }

    /// Moves the memories to the model the user wants, or embeds them again in it.
    pub async fn reembed_memories(&self) -> Result<()> {
        self.memory_provider().await?.reembed_memories().await
    }

    /// Starts a move when the server's default changed under a user who picked none.
    pub(crate) async fn reconcile_memory_space(&self) -> Result<()> {
        if !self
            .memory_capabilities()
            .await
            .is_ok_and(|cap| cap.embedding_models)
        {
            return Ok(());
        }

        self.store.reconcile_space(&self.key).await
    }

    /// Embeds the next `batch` memories of a move, or ends it.
    pub(crate) async fn move_memories(&self, batch: usize) -> Result<Moved> {
        if !self
            .memory_capabilities()
            .await
            .is_ok_and(|cap| cap.embedding_models)
        {
            return Ok(Moved::Done);
        }

        self.store.move_step(&self.key, batch).await
    }

    /// Stops a move until the user retries it.
    pub(crate) async fn fail_memory_move(&self, error: &str) -> Result<()> {
        self.store.fail_move(&self.key, error).await
    }

    /// Embeds up to `batch` memories missing a vector in the model they are in.
    pub(crate) async fn heal_memory_vectors(&self, batch: usize) -> Result<usize> {
        if !self
            .memory_capabilities()
            .await
            .is_ok_and(|cap| cap.embedding_models)
        {
            return Ok(0);
        }

        self.store.heal_vectors(&self.key, batch).await
    }
}
