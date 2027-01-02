//! Built-in native Postgres memory adapter wrapping `Store`.
//!
//! Preserves 100% of Thingy's scoped CRUD, hybrid RRF + 2-hop entity-graph recall,
//! version history, temporal validity, embedding space moves, and deletion.

use std::collections::HashMap;

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use flashmind::memory::search::rrf_fuse;

use crate::{
    account::user::UserKey,
    memory::memories::{
        Hit, Remembered, Signal, asks_about_past, clip, crowded_scopes, embeddings::Cut, hit,
        profile,
    },
    protocol::{EmbeddingSettings, MemoryBackendKind},
    store::{Candidates, Fact, MemoryRow, Pick, Scope, Scored, Store, Superseded},
};

use super::{
    MemoryCapabilities, MemoryProvider,
    types::{PrefetchQuery, TurnSync},
};

/// Default memory provider backed by Thingy's Postgres tables and `Spaces` vector store.
pub struct NativeMemoryProvider {
    store: Store,
    user: UserKey,
}

impl NativeMemoryProvider {
    pub fn new(store: Store, user: UserKey) -> Self {
        Self { store, user }
    }

    async fn note_signal(&self, scope: &Scope, signal: Signal) {
        if let Err(error) = self.store.note_signal(&self.user, scope, signal).await {
            log::warn!(
                "native memory signal update failed; user={} scope={} error={error}",
                self.user.as_ref(),
                scope.kind()
            );
        }
    }
}

#[async_trait]
impl MemoryProvider for NativeMemoryProvider {
    fn kind(&self) -> MemoryBackendKind {
        MemoryBackendKind::Native
    }

    fn capabilities(&self) -> MemoryCapabilities {
        MemoryCapabilities::NATIVE
    }

    async fn prefetch(&self, recall: &PrefetchQuery<'_>) -> Result<Vec<Scored>> {
        const TOP: usize = 6;
        const CANDIDATES: usize = 32;
        const KEYWORD_CANDIDATES: usize = 10;
        const SPAN_CANDIDATES: usize = 40;
        const SPAN_ONLY: usize = 3;
        const SPAN_SCORE: f32 = 0.5;
        const RRF_K: f32 = 60.0;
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
            .memory_space(&self.user)
            .await?
            .map_or_else(|| self.store.default_embedding_model(), |space| space.model);
        let (Some(floor), Some(word_floor)) = (
            model.recall_score(recall.sensitivity),
            model.keyword_recall_score(recall.sensitivity),
        ) else {
            return Ok(Vec::new());
        };
        let with_context = recall.with_context.trim();
        let today = recall.today;
        let zone = recall.zone;

        let alone = self
            .store
            .similar_memories(&self.user, message, floor, CANDIDATES);
        let in_context = async {
            match with_context != message && !with_context.is_empty() {
                true => {
                    self.store
                        .similar_memories(&self.user, with_context, floor, CANDIDATES)
                        .await
                }
                false => Ok((None, Vec::new())),
            }
        };
        let words = self
            .store
            .keyword_memories(&self.user, &keywords, KEYWORD_CANDIDATES);
        let between = async {
            match recall.span {
                Some((from, to)) => {
                    self.store
                        .memories_between(&self.user, from, to, zone, SPAN_CANDIDATES)
                        .await
                }
                None => Ok(Vec::new()),
            }
        };

        let ((query, alone), (context_query, in_context), mut words, between) =
            tokio::try_join!(alone, in_context, words, between)?;

        let mut close: Vec<Scored> = Vec::new();

        for found in alone.into_iter().chain(in_context) {
            match close.iter_mut().find(|known| known.row.id == found.row.id) {
                Some(known) => known.score = known.score.max(found.score),
                None => close.push(found),
            }
        }

        let mut word_scores = HashMap::new();

        if let Some(query) = &query {
            let unscored: Vec<String> = words
                .iter()
                .filter(|row| !close.iter().any(|found| found.row.id == row.id))
                .map(|row| row.id.clone())
                .collect();
            word_scores = self
                .store
                .vector_scores(&self.user, query, &unscored)
                .await?;

            if let Some(context_query) = &context_query {
                for (id, score) in self
                    .store
                    .vector_scores(&self.user, context_query, &unscored)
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

        let mut then = Vec::new();
        let mut then_only = Vec::new();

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

        if asks_about_past(message) {
            ranked.extend(then_only.into_iter().take(SPAN_ONLY));
        }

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
                        &self.user,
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

    async fn memory_profile(&self, today: NaiveDate) -> Result<Option<String>> {
        let mut base = profile(&self.store.profile_rows(&self.user).await?, today);

        let people = self.store.list_person_profiles(&self.user).await?;
        let people_lines: Vec<String> = people
            .into_iter()
            .filter(|p| !p.relation.trim().is_empty() || !p.summary.trim().is_empty())
            .take(8)
            .map(|p| {
                let rel = if p.relation.trim().is_empty() {
                    String::new()
                } else {
                    format!(" ({})", p.relation.trim())
                };
                let summary = if p.summary.trim().is_empty() {
                    String::new()
                } else {
                    format!(": {}", p.summary.trim())
                };
                format!("- {}{rel}{summary}", p.name)
            })
            .collect();

        if !people_lines.is_empty() {
            let block = format!("Key people:\n{}", people_lines.join("\n"));
            base = Some(match base {
                Some(existing) => format!("{existing}\n\n{block}"),
                None => block,
            });
        }

        Ok(base)
    }

    async fn remembered_languages(&self, today: NaiveDate) -> Result<Option<String>> {
        let rows = self.store.memories_containing(&self.user, "speaks").await?;
        Ok(crate::memory::memories::languages(&rows, today).map(str::to_owned))
    }

    async fn sync_turn(&self, _turn: &TurnSync) -> Result<()> {
        // Native post-turn learning runs through `memory_keeper` in `app::learning::keep_now`.
        Ok(())
    }

    async fn store_fact(&self, fact: Fact<'_>) -> Result<String> {
        self.store.add_memory(&self.user, fact).await
    }

    async fn remember_fact(&self, fact: Fact<'_>) -> Result<Remembered> {
        let scope = fact.scope.clone().unwrap_or_default();
        let closest = self
            .store
            .closest_memory(&self.user, fact.content, &scope, Cut::Near)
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
            let replacement = Fact {
                valid: Some(fact.valid.unwrap_or_default()),
                ..fact.clone()
            };

            if self
                .store
                .replace_memory(&self.user, &found.row.id, replacement, None)
                .await?
            {
                return Ok(Remembered {
                    id: found.row.id,
                    replaced: true,
                });
            }
        }

        let id = self.store.add_memory(&self.user, fact).await?;

        if close {
            self.note_signal(&scope, Signal::Close).await;
        }

        Ok(Remembered {
            id,
            replaced: false,
        })
    }

    async fn search(
        &self,
        query: &str,
        category: Option<&str>,
        scope: Option<&Scope>,
        limit: usize,
        include_ended: bool,
        today: NaiveDate,
    ) -> Result<Vec<Hit>> {
        let query = query.trim();
        let holds = |row: &MemoryRow| !row.valid.ended(today);

        if query.is_empty() {
            return Ok(self
                .store
                .newest_memories(&self.user, today, category, scope, limit)
                .await?
                .into_iter()
                .map(hit)
                .collect());
        }

        let found = self
            .store
            .search_memories(&self.user, query, category, scope, limit.saturating_mul(2))
            .await?;

        for crowded in crowded_scopes(&found) {
            self.note_signal(&crowded, Signal::Crowded).await;
        }

        Ok(found
            .into_iter()
            .filter(|found| {
                found.score >= found.model.score(Cut::Recallable)
                    && (include_ended || holds(&found.row))
            })
            .take(limit)
            .map(|found| hit(found.row))
            .collect())
    }

    async fn list_rows(&self) -> Result<Vec<MemoryRow>> {
        self.store.memory_rows(&self.user, Pick::All).await
    }

    async fn memories_by_ids(&self, ids: &[String]) -> Result<Vec<MemoryRow>> {
        self.store.memories_by_ids(&self.user, ids).await
    }

    async fn forget(&self, id: &str) -> Result<bool> {
        self.store.forget(&self.user, id).await
    }

    async fn forget_all(&self) -> Result<u64> {
        self.store.forget_all(&self.user).await
    }

    async fn delete_account(&self) -> Result<()> {
        Ok(())
    }

    async fn edit_fact(&self, id: &str, content: &str, category: Option<&str>) -> Result<bool> {
        self.store
            .edit_memory(&self.user, id, content, category)
            .await
    }

    async fn replace_fact(
        &self,
        id: &str,
        fact: Fact<'_>,
        reason: Option<&str>,
    ) -> Result<Option<String>> {
        let replaced = self
            .store
            .replace_memory(&self.user, id, fact, reason)
            .await?;
        Ok(replaced.then(|| id.to_owned()))
    }

    async fn retract_fact(&self, id: &str, reason: &str) -> Result<bool> {
        self.store.retract_memory(&self.user, id, reason).await
    }

    async fn memories_between(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        zone: Tz,
        limit: usize,
    ) -> Result<Vec<Hit>> {
        Ok(self
            .store
            .memories_between(&self.user, from, to, zone, limit)
            .await?
            .into_iter()
            .map(hit)
            .collect())
    }

    async fn memory_history(&self, id: &str) -> Result<Vec<Superseded>> {
        self.store.memory_history(&self.user, id).await
    }

    async fn all_memory_history(&self) -> Result<Vec<Superseded>> {
        self.store.all_memory_history(&self.user).await
    }

    async fn embedding_settings(&self) -> Result<EmbeddingSettings> {
        self.store.embedding_settings(&self.user).await
    }

    async fn set_embedding_model(&self, model: Option<&str>) -> Result<()> {
        self.store.set_embedding_model(&self.user, model).await
    }

    async fn retry_embedding_move(&self) -> Result<()> {
        self.store.retry_embedding_move(&self.user).await
    }

    async fn reembed_memories(&self) -> Result<()> {
        self.store.reembed_memories(&self.user).await
    }
}
