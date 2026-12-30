//! Durable work, clustering, atomic compaction commits, and reversible undo history
//! for the user's unified memory improvement worker. No source message text is archived.

use super::{Meta, Store, USER, expiry, history::HISTORY_OF, meta::now_text};
use crate::{
    account::user::UserKey,
    memory::memories::graph::{ClusterItem, CompactOp, Observation},
    protocol::{ImprovementEvent, ImprovementStatus as Status, MemoryImprovement, MemorySource},
    store::{MEMORY_CATEGORIES, MemoryKind, MemoryRow, merge_refs, pg_text},
};
use anyhow::{Result, ensure};
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use pgvector::Vector;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Row, types::Json};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

const HISTORY: usize = 6;
const ACTIVITY: usize = 50;
/// Most completed runs retaining full row-level undo snapshots in `memory_spaces.improvements`.
const MAX_UNDO_RUNS: usize = 3;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct SavedMemoryState {
    pub id: String,
    pub content: String,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub meta: Vec<(String, String)>,
    pub observation: Option<Observation>,
    pub observation_reviewed: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) enum RunChange {
    Updated {
        before: SavedMemoryState,
        after_content: String,
        history_id: Option<String>,
    },
    Retired {
        before: SavedMemoryState,
    },
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Improvement {
    pub report: MemoryImprovement,
    pub pending: Vec<String>,
    #[serde(default)]
    pub changes: Vec<RunChange>,
}

pub(crate) enum UndoOutcome {
    Undone(MemoryImprovement),
    NotFound,
    Conflict(&'static str),
}

impl Improvement {
    pub(crate) fn new(pending: Vec<String>, automatic: bool, sources: bool) -> Result<Self> {
        let started = Utc::now().to_rfc3339();
        Ok(Self {
            report: MemoryImprovement {
                id: Uuid::new_v4(),
                status: Status::Queued,
                automatic,
                sources,
                source_reads: 0,
                source_unavailable: false,
                updated: started.clone(),
                started,
                total: u32::try_from(pending.len())?,
                relations: 0,
                observations: 0,
                skipped: 0,
                folded: 0,
                pruned: 0,
                can_undo: false,
                undone: false,
                batches: 0,
                activity: Vec::new(),
            },
            pending,
            changes: Vec::new(),
        })
    }

    pub(crate) fn active(&self) -> bool {
        matches!(
            self.report.status,
            Status::Queued | Status::Running | Status::Pausing
        )
    }

    pub(crate) fn event(&mut self, message: impl Into<String>, memory_id: Option<String>) {
        self.report.activity.push(ImprovementEvent {
            at: Utc::now().to_rfc3339(),
            message: message.into(),
            memory_id,
        });
    }

    pub(crate) fn fail(&mut self, message: &str) {
        self.report.status = Status::Failed;
        self.event(message, None);
    }

    /// Checkpoint outcomes in the transaction that wrote the batch. Honor
    /// a pause requested while the model was running, without locking during inference.
    pub(super) async fn checkpoint(&mut self, tx: &mut PgConnection, user: &UserKey) -> Result<()> {
        let mut jobs = locked(tx, user).await?;
        let current = jobs
            .iter_mut()
            .find(|job| job.report.id == self.report.id && job.active())
            .ok_or_else(|| anyhow::anyhow!("memory run is no longer active"))?;

        if self.pending.is_empty() {
            self.report.status = Status::Completed;
        } else if current.report.status == Status::Pausing && self.report.status != Status::Failed {
            self.report.status = Status::Paused;
        }
        self.report.can_undo = !self.changes.is_empty() && !self.report.undone;
        self.report.updated = Utc::now().to_rfc3339();
        let activity = &mut self.report.activity;
        activity.drain(..activity.len().saturating_sub(ACTIVITY));
        current.clone_from(self);
        trim_undo_payloads(&mut jobs);
        write(tx, user, &jobs).await
    }
}

fn trim_undo_payloads(jobs: &mut [Improvement]) {
    let mut kept = 0;
    for job in jobs.iter_mut() {
        if job.active() {
            continue;
        }
        if !job.changes.is_empty() && !job.report.undone {
            kept += 1;
            if kept > MAX_UNDO_RUNS {
                job.changes.clear();
                job.report.can_undo = false;
            }
        } else {
            job.changes.clear();
            job.report.can_undo = false;
        }
    }
}

async fn locked(tx: &mut PgConnection, user: &UserKey) -> Result<Vec<Improvement>> {
    let Json(jobs) =
        sqlx::query_scalar("SELECT improvements FROM memory_spaces WHERE user_id=$1 FOR UPDATE")
            .bind(user.as_ref())
            .fetch_one(tx)
            .await?;
    Ok(jobs)
}

async fn write(tx: &mut PgConnection, user: &UserKey, jobs: &[Improvement]) -> Result<()> {
    sqlx::query("UPDATE memory_spaces SET improvements=$2 WHERE user_id=$1")
        .bind(user.as_ref())
        .bind(Json(jobs))
        .execute(tx)
        .await?;
    Ok(())
}

impl Store {
    pub(crate) async fn improvements(&self, user: &UserKey) -> Result<Vec<Improvement>> {
        let jobs: Option<Json<Vec<Improvement>>> =
            sqlx::query_scalar("SELECT improvements FROM memory_spaces WHERE user_id=$1")
                .bind(user.as_ref())
                .fetch_optional(&self.pool)
                .await?;
        Ok(jobs.map(|Json(jobs)| jobs).unwrap_or_default())
    }

    /// Recheck eligibility between batches so manual graph reviews, edits and deletions win.
    /// Includes all memory kinds (`fact`, `plan`, `action`, `event`, etc.) so task logs and stale
    /// items can be folded or pruned alongside lasting facts.
    pub(crate) async fn improvable(&self, user: &UserKey, ids: &[String]) -> Result<Vec<String>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        Ok(sqlx::query_scalar(
            "SELECT m.id FROM memories m
             JOIN memory_meta u ON u.memory_id=m.id AND u.key='user' AND u.value=$1
             LEFT JOIN memory_meta s ON s.memory_id=m.id AND s.key='scope'
             LEFT JOIN memory_observations o ON o.memory_id=m.id
             WHERE m.id=ANY($2) AND o.reviewed IS NOT TRUE
               AND (m.expires_at IS NULL OR m.expires_at > extract(epoch FROM now()))
             ORDER BY coalesce(s.value, ''), m.created_at DESC, m.id",
        )
        .bind(user.as_ref())
        .bind(ids)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Builds the next cohesive cluster of up to `max_size` memories in one scope from `job.pending`,
    /// pulling related subject memories (shared entity, rare words, close vectors) or same-chat action
    /// logs together, and drains vanished/reviewed head items.
    pub(crate) async fn next_cluster(
        &self,
        user: &UserKey,
        job: &mut Improvement,
        max_size: usize,
        zone: Tz,
    ) -> Result<Vec<ClusterItem>> {
        let eligible: HashSet<String> = self
            .improvable(user, &job.pending)
            .await?
            .into_iter()
            .collect();

        let mut seed_id = None;
        let mut skipped = Vec::new();
        for id in &job.pending {
            if eligible.contains(id) {
                seed_id = Some(id.clone());
                break;
            }
            skipped.push(id.clone());
        }

        for id in skipped {
            job.pending.retain(|pending| pending != &id);
            job.report.skipped += 1;
            job.event("Skipped, reviewed or no longer available", Some(id));
        }

        let Some(seed_id) = seed_id else {
            return Ok(Vec::new());
        };
        let Some(seed) = self
            .memories_by_ids(user, std::slice::from_ref(&seed_id))
            .await?
            .pop()
        else {
            job.pending.retain(|pending| pending != &seed_id);
            job.report.skipped += 1;
            return Ok(Vec::new());
        };

        let scope_key = seed.scope.stored().unwrap_or_default();
        let eligible_pending: Vec<String> = job
            .pending
            .iter()
            .filter(|id| eligible.contains(*id))
            .cloned()
            .collect();
        let same_scope_set: HashSet<String> = sqlx::query_scalar(
            "SELECT m.id FROM memories m
             JOIN memory_meta u ON u.memory_id=m.id AND u.key='user' AND u.value=$1
             LEFT JOIN memory_meta s ON s.memory_id=m.id AND s.key='scope'
             WHERE m.id=ANY($2) AND coalesce(s.value, '')=$3",
        )
        .bind(user.as_ref())
        .bind(&eligible_pending)
        .bind(&scope_key)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .collect();

        let same_scope: Vec<String> = eligible_pending
            .into_iter()
            .filter(|id| same_scope_set.contains(id))
            .collect();

        let chosen = if same_scope.len() <= max_size {
            same_scope
        } else if seed.kind == MemoryKind::Action {
            self.cluster_action_logs(user, &seed, &same_scope, max_size, zone)
                .await?
        } else {
            self.cluster_related(user, &seed, &same_scope, max_size)
                .await?
        };

        let rows = self.rows_for_ids(user, &chosen).await?;
        let recalls = self.recall_counts(&chosen).await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let count = recalls.get(&row.id).copied().unwrap_or(0);
                ClusterItem {
                    row,
                    recalls: count,
                }
            })
            .collect())
    }

    /// Pulls up to `max_extra` existing unreviewed memories in the same scope close to `seeds`
    /// so newly stored memories fold into their existing subject card on the incremental pass.
    pub(crate) async fn expand_with_neighbors(
        &self,
        user: &UserKey,
        seeds: Vec<MemoryRow>,
        max_extra: usize,
    ) -> Result<Vec<ClusterItem>> {
        let Some(first) = seeds.first() else {
            return Ok(Vec::new());
        };
        let scope_key = first.scope.stored().unwrap_or_default();
        let seed_ids: Vec<String> = seeds.iter().map(|r| r.id.clone()).collect();
        let mut rows = seeds;

        if max_extra > 0 {
            let candidates: Vec<String> = sqlx::query_scalar(
                "SELECT m.id FROM memories m
                 JOIN memory_meta u ON u.memory_id=m.id AND u.key='user' AND u.value=$1
                 LEFT JOIN memory_meta s ON s.memory_id=m.id AND s.key='scope'
                 LEFT JOIN memory_observations o ON o.memory_id=m.id
                 WHERE coalesce(s.value, '')=$2
                   AND NOT (m.id = ANY($3))
                   AND o.reviewed IS NOT TRUE
                   AND (m.expires_at IS NULL OR m.expires_at > extract(epoch FROM now()))
                 ORDER BY m.created_at DESC, m.id
                 LIMIT 500",
            )
            .bind(user.as_ref())
            .bind(&scope_key)
            .bind(&seed_ids)
            .fetch_all(&self.pool)
            .await?;

            if !candidates.is_empty() {
                let combined_text = rows
                    .iter()
                    .map(|r| r.content.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                let mut extra_ids = self
                    .lexical_or_entity_neighbors(&seed_ids, &combined_text, &candidates, max_extra)
                    .await?;

                if extra_ids.len() < max_extra {
                    let seed_refs: Vec<&str> = seed_ids.iter().map(String::as_str).collect();
                    let mut pool: Vec<&str> = candidates.iter().map(String::as_str).collect();
                    pool.extend(seed_refs.iter().copied());
                    for near in self.closest_among(user, &seed_refs, &pool, 2).await? {
                        if extra_ids.len() >= max_extra {
                            break;
                        }
                        if !seed_ids.contains(&near) && !extra_ids.contains(&near) {
                            extra_ids.push(near);
                        }
                    }
                }

                if !extra_ids.is_empty() {
                    rows.extend(self.rows_for_ids(user, &extra_ids).await?);
                }
            }
        }

        let all_ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
        let recalls = self.recall_counts(&all_ids).await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let count = recalls.get(&row.id).copied().unwrap_or(0);
                ClusterItem {
                    row,
                    recalls: count,
                }
            })
            .collect())
    }

    /// Memories due for periodic background maintenance: unfiled rows, idle raw action logs,
    /// ended non-user memories, and scopes flagged by `curation_needs`.
    pub(crate) async fn due_for_compaction(
        &self,
        user: &UserKey,
        today: NaiveDate,
        idle_logs_before: DateTime<Utc>,
    ) -> Result<Vec<String>> {
        let idle_cutoff = super::meta::time_text(idle_logs_before);
        let today_text = today.to_string();
        let mut due: Vec<String> = sqlx::query_scalar(
            "SELECT m.id FROM memories m
             JOIN memory_meta u ON u.memory_id=m.id AND u.key='user' AND u.value=$1
             LEFT JOIN memory_meta cat ON cat.memory_id=m.id AND cat.key='category'
             LEFT JOIN memory_meta k ON k.memory_id=m.id AND k.key='kind'
             LEFT JOIN memory_meta src ON src.memory_id=m.id AND src.key='source'
             LEFT JOIN memory_meta upd ON upd.memory_id=m.id AND upd.key='updated'
             LEFT JOIN memory_meta vu ON vu.memory_id=m.id AND vu.key='valid_until'
             LEFT JOIN memory_meta mi ON mi.memory_id=m.id AND mi.key='merged_into'
             LEFT JOIN memory_observations o ON o.memory_id=m.id
             WHERE o.reviewed IS NOT TRUE
               AND (m.expires_at IS NULL OR m.expires_at > extract(epoch FROM now()))
               AND (
                   cat.value IS NULL OR NOT (cat.value = ANY($2))
                   OR (k.value = 'action' AND mi.value IS NULL AND coalesce(upd.value, '') <= $3)
                   OR (coalesce(src.value, 'learned') <> 'user' AND vu.value IS NOT NULL AND vu.value < $4)
               )
             ORDER BY m.created_at DESC, m.id
             LIMIT 200",
        )
        .bind(user.as_ref())
        .bind(MEMORY_CATEGORIES)
        .bind(&idle_cutoff)
        .bind(&today_text)
        .fetch_all(&self.pool)
        .await?;

        let (rows, states) = tokio::try_join!(
            self.memory_rows(user, super::Pick::Curated),
            self.curation_states(user)
        )?;
        let needs = crate::memory::memories::curation_needs(&rows, &states, Utc::now().naive_utc());
        let seen: HashSet<String> = due.iter().cloned().collect();

        for need in needs
            .into_iter()
            .take(crate::memory::memories::MAX_SCOPES_PER_SWEEP)
        {
            let scope_rows: Vec<&MemoryRow> =
                rows.iter().filter(|r| r.scope == need.scope).collect();
            let size = scope_rows.len();
            let counted = states.get(&need.scope).cloned().unwrap_or_default();
            for row in scope_rows.into_iter().take(60) {
                if !seen.contains(&row.id) && !due.contains(&row.id) {
                    due.push(row.id.clone());
                }
            }
            self.mark_curated(user, &need.scope, size, &counted).await?;
        }

        Ok(due)
    }

    async fn cluster_action_logs(
        &self,
        user: &UserKey,
        seed: &MemoryRow,
        same_scope: &[String],
        max_size: usize,
        zone: Tz,
    ) -> Result<Vec<String>> {
        let action_ids: Vec<String> = sqlx::query_scalar(
            "SELECT m.id FROM memories m
             JOIN memory_meta k ON k.memory_id=m.id AND k.key='kind' AND k.value='action'
             WHERE m.id=ANY($1)
             ORDER BY m.created_at ASC, m.id",
        )
        .bind(same_scope)
        .fetch_all(&self.pool)
        .await?;
        let logs = self.rows_for_ids(user, &action_ids).await?;
        let seed_chat = seed.origin.as_ref().and_then(|o| o.chat(seed.source));
        let seed_day = seed.at.with_timezone(&zone).date_naive();

        let mut chosen = vec![seed.id.clone()];
        let push_matching = |chosen: &mut Vec<String>, same_day_only: bool| {
            for row in &logs {
                if chosen.len() >= max_size {
                    break;
                }
                if row.id == seed.id || chosen.contains(&row.id) {
                    continue;
                }
                let chat = row.origin.as_ref().and_then(|o| o.chat(row.source));
                let day = row.at.with_timezone(&zone).date_naive();
                if chat == seed_chat && (!same_day_only || day == seed_day) {
                    chosen.push(row.id.clone());
                }
            }
        };
        push_matching(&mut chosen, true);
        push_matching(&mut chosen, false);
        for row in &logs {
            if chosen.len() >= max_size {
                break;
            }
            if !chosen.contains(&row.id) {
                chosen.push(row.id.clone());
            }
        }
        Ok(chosen)
    }

    async fn cluster_related(
        &self,
        user: &UserKey,
        seed: &MemoryRow,
        same_scope: &[String],
        max_size: usize,
    ) -> Result<Vec<String>> {
        let mut chosen = vec![seed.id.clone()];
        let needed = max_size.saturating_sub(1);
        if needed == 0 {
            return Ok(chosen);
        }

        let lexical = self
            .lexical_or_entity_neighbors(
                std::slice::from_ref(&seed.id),
                &seed.content,
                same_scope,
                needed,
            )
            .await?;
        for id in lexical {
            if chosen.len() >= max_size {
                break;
            }
            if !chosen.contains(&id) {
                chosen.push(id);
            }
        }

        if chosen.len() < max_size {
            let scope_refs: Vec<&str> = same_scope.iter().map(String::as_str).collect();
            let near = self
                .closest_among(user, &[seed.id.as_str()], &scope_refs, max_size)
                .await?;
            for id in near {
                if chosen.len() >= max_size {
                    break;
                }
                if !chosen.contains(&id) {
                    chosen.push(id);
                }
            }
        }

        for id in same_scope {
            if chosen.len() >= max_size {
                break;
            }
            if !chosen.contains(id) {
                chosen.push(id.clone());
            }
        }

        Ok(chosen)
    }

    async fn lexical_or_entity_neighbors(
        &self,
        seed_ids: &[String],
        seed_text: &str,
        candidates: &[String],
        limit: usize,
    ) -> Result<Vec<String>> {
        if candidates.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }

        Ok(sqlx::query_scalar(
            "WITH seed_entities AS (
                 SELECT coalesce(array_agg(DISTINCT e), '{}'::uuid[]) AS entities
                 FROM memory_observations o, unnest(o.entities) AS e
                 WHERE o.memory_id = ANY($1)
             ),
             terms AS (
                 SELECT DISTINCT word FROM regexp_split_to_table(lower($2), '[^[:alnum:]]+') AS word
                 WHERE length(word) >= 4
                   AND to_tsvector('english', word) <> ''::tsvector
                   AND to_tsvector('spanish', word) <> ''::tsvector
             ),
             rare AS (
                 SELECT t.word
                 FROM terms t
                 JOIN memories m ON m.id = ANY($3) AND m.fts @@ to_tsquery('simple', quote_literal(t.word))
                 GROUP BY t.word
                 HAVING count(*) <= 25
             )
             SELECT m.id
             FROM memories m
             LEFT JOIN memory_observations o ON o.memory_id = m.id
             LEFT JOIN rare r ON m.fts @@ to_tsquery('simple', quote_literal(r.word))
             WHERE m.id = ANY($3) AND NOT (m.id = ANY($1))
               AND (
                   (o.entities IS NOT NULL AND o.entities && (SELECT entities FROM seed_entities))
                   OR r.word IS NOT NULL
               )
             GROUP BY m.id, o.entities
             ORDER BY
                 coalesce(o.entities && (SELECT entities FROM seed_entities), false) DESC,
                 count(r.word) DESC,
                 m.id
             LIMIT $4",
        )
        .bind(seed_ids)
        .bind(seed_text)
        .bind(candidates)
        .bind(i64::try_from(limit)?)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn rows_for_ids(&self, user: &UserKey, ids: &[String]) -> Result<Vec<MemoryRow>> {
        let mut by_id: HashMap<String, MemoryRow> = self
            .memories_by_ids(user, ids)
            .await?
            .into_iter()
            .map(|r| (r.id.clone(), r))
            .collect();
        Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
    }

    async fn snapshot_states(
        &self,
        user: &UserKey,
        ids: &[String],
    ) -> Result<HashMap<String, SavedMemoryState>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }

        let rows = sqlx::query(
            "SELECT m.id, m.content, m.created_at, m.expires_at,
                    array_agg(mm.key ORDER BY mm.key) AS keys,
                    array_agg(mm.value ORDER BY mm.key) AS vals
             FROM memories m
             JOIN memory_meta mm ON mm.memory_id = m.id
             WHERE m.id = ANY($1)
               AND EXISTS (
                   SELECT 1 FROM memory_meta u
                   WHERE u.memory_id = m.id AND u.key = $2 AND u.value = $3
               )
             GROUP BY m.id, m.content, m.created_at, m.expires_at",
        )
        .bind(ids)
        .bind(USER)
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;

        let obs_rows: Vec<(String, Option<Json<Observation>>, bool)> = sqlx::query_as(
            "SELECT memory_id, observation, reviewed
             FROM memory_observations
             WHERE memory_id = ANY($1)",
        )
        .bind(ids)
        .fetch_all(&self.pool)
        .await?;
        let mut obs_map: HashMap<String, (Option<Observation>, bool)> = obs_rows
            .into_iter()
            .map(|(id, obs, rev)| (id, (obs.map(|Json(o)| o), rev)))
            .collect();

        let mut snapshots = HashMap::with_capacity(rows.len());
        for row in rows {
            let id: String = row.try_get("id")?;
            let keys: Vec<String> = row.try_get("keys")?;
            let vals: Vec<String> = row.try_get("vals")?;
            let (observation, observation_reviewed) = obs_map.remove(&id).unwrap_or((None, false));
            snapshots.insert(
                id.clone(),
                SavedMemoryState {
                    id,
                    content: row.try_get("content")?,
                    created_at: row.try_get("created_at")?,
                    expires_at: row.try_get("expires_at")?,
                    meta: keys.into_iter().zip(vals).collect(),
                    observation,
                    observation_reviewed,
                },
            );
        }
        Ok(snapshots)
    }

    /// Commits a batch of cluster compaction operations, recording row-level undo snapshots,
    /// updating embeddings and observations, marking checked timestamps, and checkpointing `job`.
    pub(crate) async fn apply_compaction(
        &self,
        user: &UserKey,
        ops: Vec<CompactOp>,
        job: &mut Improvement,
    ) -> Result<Vec<String>> {
        if ops.is_empty() {
            return Ok(Vec::new());
        }

        let all_ids: Vec<String> = ops
            .iter()
            .flat_map(CompactOp::covered_ids)
            .map(str::to_owned)
            .collect();
        let snapshots = self.snapshot_states(user, &all_ids).await?;
        let space = self.memory_space(user).await?;

        let model_id = space
            .as_ref()
            .map_or_else(|| self.default_embedding_model().id, |s| s.model.id);

        let mut handled = Vec::new();
        let mut checked_ids = Vec::new();

        for op in ops {
            match op {
                CompactOp::Unchanged { row } => {
                    let Some(snap) = snapshots.get(&row.id) else {
                        continue;
                    };
                    if snap.content != row.content || snap.observation_reviewed {
                        continue;
                    }
                    if !row.kind.is_episode() {
                        self.mark_observation_visited(&row, model_id).await?;
                    }
                    job.pending.retain(|id| id != &row.id);
                    job.report.skipped += 1;
                    job.event("Reviewed, no change needed", Some(row.id.clone()));
                    checked_ids.push(row.id.clone());
                    handled.push(row.id);
                }
                CompactOp::Prune { row, reason } => {
                    if matches!(row.source, MemorySource::User {}) {
                        continue;
                    }
                    let Some(snap) = snapshots.get(&row.id).cloned() else {
                        continue;
                    };
                    if snap.content != row.content || snap.observation_reviewed {
                        continue;
                    }
                    if !self.retract_memory(user, &row.id, &reason).await? {
                        continue;
                    }
                    sqlx::query("DELETE FROM memory_observations WHERE memory_id = $1")
                        .bind(&row.id)
                        .execute(&self.pool)
                        .await?;
                    job.changes.push(RunChange::Retired { before: snap });
                    job.pending.retain(|id| id != &row.id);
                    job.report.pruned += 1;
                    job.event(format!("Pruned: {reason}"), Some(row.id.clone()));
                    handled.push(row.id);
                }
                CompactOp::Save { row, kept, dropped } => {
                    let Some(keep_snap) = snapshots.get(&row.id).cloned() else {
                        continue;
                    };
                    if keep_snap.content != row.content || keep_snap.observation_reviewed {
                        continue;
                    }
                    let mut drop_snaps = Vec::with_capacity(dropped.len());
                    let mut drop_conflict = false;
                    for drop_row in &dropped {
                        match snapshots.get(&drop_row.id) {
                            Some(snap)
                                if snap.content == drop_row.content
                                    && !snap.observation_reviewed =>
                            {
                                drop_snaps.push((drop_row, snap.clone()));
                            }
                            _ => {
                                drop_conflict = true;
                                break;
                            }
                        }
                    }
                    if drop_conflict {
                        continue;
                    }

                    let mut next_row = (*row).clone();
                    let mut combined_refs = row.refs.clone();
                    for (drop_row, _) in &drop_snaps {
                        if let Some(origin_ref) = drop_row
                            .origin
                            .as_ref()
                            .and_then(|o| o.to_memory_ref(drop_row.source))
                        {
                            combined_refs = merge_refs(&combined_refs, &[origin_ref]);
                        }
                        combined_refs = merge_refs(&combined_refs, &drop_row.refs);
                    }

                    let content_changed = kept.content != row.content;
                    let valid_changed = kept.valid != row.valid;
                    next_row.content = pg_text(&kept.content).into_owned();
                    next_row.category = kept.category;
                    next_row.source = kept.source;
                    next_row.kind = kept.kind;
                    next_row.valid = kept.valid;
                    next_row.core = kept.core;
                    next_row.refs = combined_refs;
                    if !next_row.kind.is_log() {
                        next_row.merged_into = None;
                    }
                    if content_changed || valid_changed || !dropped.is_empty() {
                        next_row.updated_at = now_text();
                    }

                    let meta_changed = next_row.category != row.category
                        || next_row.source != row.source
                        || next_row.kind != row.kind
                        || next_row.core != row.core
                        || next_row.refs != row.refs
                        || valid_changed;
                    let obs_changed =
                        kept.observation.is_some() && kept.observation != keep_snap.observation;

                    if content_changed || meta_changed || !dropped.is_empty() {
                        let pairs = Meta::of(user, &next_row, &next_row.updated_at).pairs();
                        let pair_refs: Vec<(&str, &str)> =
                            pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
                        let expires = expiry(&next_row.valid, next_row.kind);

                        if content_changed {
                            if let Some(space) = &space {
                                let text = next_row.content.clone();
                                self.embedding_for(user, async {
                                    Ok(space
                                        .store
                                        .update(
                                            &next_row.id,
                                            Some(&text),
                                            Some(&pair_refs),
                                            Some(expires),
                                        )
                                        .await?)
                                })
                                .await?;
                            } else {
                                self.update_raw_memory_for_compaction(
                                    &next_row.id,
                                    &next_row.content,
                                    expires,
                                    &pair_refs,
                                )
                                .await?;
                            }
                        } else {
                            self.memories
                                .any()
                                .update(&next_row.id, None, Some(&pair_refs), Some(expires))
                                .await?;
                        }
                    }

                    let history_id = if content_changed || valid_changed {
                        let reason = if dropped.is_empty() {
                            Some("Refined during consolidation")
                        } else {
                            Some("Consolidated related memories")
                        };
                        Some(self.supersede(user, &row, &next_row.id, reason).await?)
                    } else {
                        None
                    };

                    for (drop_row, drop_snap) in drop_snaps {
                        if self.retire_memory(user, &drop_row.id, &next_row.id).await? {
                            sqlx::query("DELETE FROM memory_observations WHERE memory_id = $1")
                                .bind(&drop_row.id)
                                .execute(&self.pool)
                                .await?;
                            job.changes.push(RunChange::Retired { before: drop_snap });
                            job.pending.retain(|id| id != &drop_row.id);
                            job.report.folded += 1;
                            handled.push(drop_row.id.clone());
                        }
                    }

                    // Write observation after any `memories.content` update because the
                    // `invalidate_observation` trigger clears `memory_observations` on content change.
                    let final_obs = kept.observation.or_else(|| {
                        (!content_changed && !next_row.kind.is_episode())
                            .then(|| keep_snap.observation.clone())
                            .flatten()
                    });
                    if (content_changed || obs_changed) && final_obs.is_some() {
                        self.put_compacted_observation(user, &next_row, final_obs.as_ref())
                            .await?;
                    } else if !next_row.kind.is_episode() {
                        self.mark_observation_visited(&next_row, model_id).await?;
                    }

                    if content_changed || meta_changed || obs_changed || !dropped.is_empty() {
                        job.changes.push(RunChange::Updated {
                            before: keep_snap,
                            after_content: next_row.content.clone(),
                            history_id,
                        });
                    }

                    job.pending.retain(|id| id != &next_row.id);
                    match &final_obs {
                        Some(o) if o.ids().len() == 2 => job.report.relations += 1,
                        Some(_) => job.report.observations += 1,
                        None => job.report.skipped += 1,
                    }

                    let event_msg = if !dropped.is_empty() {
                        format!("Folded {} memories into 1 card", dropped.len() + 1)
                    } else if content_changed {
                        "Tightened memory card".to_owned()
                    } else if obs_changed {
                        "Filed and linked memory".to_owned()
                    } else {
                        "Filed memory".to_owned()
                    };
                    job.event(event_msg, Some(next_row.id.clone()));
                    checked_ids.push(next_row.id.clone());
                    handled.push(next_row.id);
                }
            }
        }

        if !job.report.automatic && !checked_ids.is_empty() {
            let refs: Vec<&str> = checked_ids.iter().map(String::as_str).collect();
            self.mark_checked(user, &refs).await?;
        }

        let mut tx = self.pool.begin().await?;
        if handled.is_empty() {
            job.fail("No changes saved. Memories in this cluster changed concurrently.");
        }
        job.checkpoint(&mut tx, user).await?;
        tx.commit().await?;
        Ok(handled)
    }

    async fn update_raw_memory_for_compaction(
        &self,
        id: &str,
        content: &str,
        expires_at: Option<i64>,
        pairs: &[(&str, &str)],
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE memories SET content = $2, expires_at = $3 WHERE id = $1")
            .bind(id)
            .bind(content)
            .bind(expires_at)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM memory_meta WHERE memory_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for (key, value) in pairs {
            sqlx::query("INSERT INTO memory_meta (memory_id, key, value) VALUES ($1, $2, $3)")
                .bind(id)
                .bind(*key)
                .bind(*value)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("DELETE FROM memory_vectors WHERE memory_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn mark_observation_visited(&self, row: &MemoryRow, model_id: &str) -> Result<()> {
        let scope = row.scope.stored().unwrap_or_default();
        sqlx::query(
            "INSERT INTO memory_observations (memory_id, scope, entities, observation, model, embedding, reviewed)
             VALUES ($1, $2, '{}'::uuid[], NULL, $3, NULL, false)
             ON CONFLICT (memory_id) DO NOTHING",
        )
        .bind(&row.id)
        .bind(scope)
        .bind(model_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn put_compacted_observation(
        &self,
        user: &UserKey,
        row: &MemoryRow,
        observation: Option<&Observation>,
    ) -> Result<()> {
        let Some(space) = self.memory_space(user).await? else {
            if let Some(obs) = observation {
                let scope = row.scope.stored().unwrap_or_default();
                sqlx::query(
                    "INSERT INTO memory_observations (memory_id, scope, entities, observation, model, embedding, reviewed)
                     VALUES ($1, $2, $3, $4, $5, NULL, false)
                     ON CONFLICT (memory_id) DO UPDATE
                     SET scope = excluded.scope, entities = excluded.entities,
                         observation = excluded.observation, model = excluded.model, embedding = NULL
                     WHERE NOT memory_observations.reviewed",
                )
                .bind(&row.id)
                .bind(scope)
                .bind(obs.ids())
                .bind(Json(obs))
                .bind(self.default_embedding_model().id)
                .execute(&self.pool)
                .await?;
            }
            return Ok(());
        };

        let scope = row.scope.stored().unwrap_or_default();
        let entities = observation.map(Observation::ids).unwrap_or_default();
        let vector = match observation.and_then(|o| o.search_text(row)) {
            Some(text) => Some(Vector::from(
                self.embedding_for(user, async {
                    Ok(space.store.embedder().embed(&text).await?)
                })
                .await?,
            )),
            None => None,
        };
        sqlx::query(
            "INSERT INTO memory_observations (memory_id, scope, entities, observation, model, embedding, reviewed)
             VALUES ($1, $2, $3, $4, $5, $6, false)
             ON CONFLICT (memory_id) DO UPDATE
             SET scope = excluded.scope, entities = excluded.entities,
                 observation = excluded.observation, model = excluded.model, embedding = excluded.embedding
             WHERE NOT memory_observations.reviewed",
        )
        .bind(&row.id)
        .bind(scope)
        .bind(entities)
        .bind(observation.map(Json))
        .bind(space.model.id)
        .bind(vector)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Reverses all changes recorded on run `id` (newest first), keeping any memories the user
    /// manually edited after the run.
    pub(crate) async fn undo_improvement(&self, user: &UserKey, id: Uuid) -> Result<UndoOutcome> {
        let changes = {
            let mut tx = self.pool.begin().await?;
            let jobs = locked(&mut tx, user).await?;
            let Some(job) = jobs.iter().find(|j| j.report.id == id) else {
                return Ok(UndoOutcome::NotFound);
            };
            if job.active() {
                return Ok(UndoOutcome::Conflict(
                    "Pause or finish this memory run before undoing it.",
                ));
            }
            if job.report.undone || job.changes.is_empty() {
                return Ok(UndoOutcome::Conflict(
                    "This memory run has nothing left to undo.",
                ));
            }
            job.changes.clone()
        };

        let mut restored = 0usize;
        let mut kept_newer = 0usize;

        for change in changes.into_iter().rev() {
            match change {
                RunChange::Updated {
                    before,
                    after_content,
                    history_id,
                } => {
                    let current: Option<String> = sqlx::query_scalar(
                        "SELECT m.content FROM memories m
                         JOIN memory_meta u ON u.memory_id = m.id AND u.key = $1 AND u.value = $2
                         WHERE m.id = $3",
                    )
                    .bind(USER)
                    .bind(user.as_ref())
                    .bind(&before.id)
                    .fetch_optional(&self.pool)
                    .await?;

                    if current.as_deref() != Some(after_content.as_str()) {
                        kept_newer += 1;
                        continue;
                    }

                    let reembed = before.content != after_content;
                    self.restore_saved_state(user, &before, reembed).await?;
                    if let Some(hid) = history_id {
                        sqlx::query(
                            "DELETE FROM memories m
                             WHERE m.id = $1
                               AND EXISTS (
                                   SELECT 1 FROM memory_meta h
                                   WHERE h.memory_id = m.id AND h.key = $2 AND h.value = $3
                               )",
                        )
                        .bind(&hid)
                        .bind(HISTORY_OF)
                        .bind(user.as_ref())
                        .execute(&self.pool)
                        .await?;
                    }
                    restored += 1;
                }
                RunChange::Retired { before } => {
                    let live_exists: bool = sqlx::query_scalar(
                        "SELECT EXISTS (
                             SELECT 1 FROM memory_meta
                             WHERE memory_id = $1 AND key = $2 AND value = $3
                         )",
                    )
                    .bind(&before.id)
                    .bind(USER)
                    .bind(user.as_ref())
                    .fetch_one(&self.pool)
                    .await?;

                    if live_exists {
                        kept_newer += 1;
                        continue;
                    }

                    self.restore_saved_state(user, &before, false).await?;
                    restored += 1;
                }
            }
        }

        let mut tx = self.pool.begin().await?;
        let mut jobs = locked(&mut tx, user).await?;
        let Some(job) = jobs.iter_mut().find(|j| j.report.id == id) else {
            return Ok(UndoOutcome::NotFound);
        };
        if job.report.undone {
            return Ok(UndoOutcome::Conflict("This memory run was already undone."));
        }
        job.changes.clear();
        job.report.undone = true;
        job.report.can_undo = false;
        job.report.updated = Utc::now().to_rfc3339();
        let message = if kept_newer > 0 {
            format!("Undid run: restored {restored} memories ({kept_newer} newer edits kept)")
        } else {
            format!("Undid run: restored {restored} memories")
        };
        job.event(message, None);
        let activity = &mut job.report.activity;
        activity.drain(..activity.len().saturating_sub(ACTIVITY));
        let report = job.report.clone();
        write(&mut tx, user, &jobs).await?;
        tx.commit().await?;

        let _ = self.heal_vectors(user, 64).await;
        Ok(UndoOutcome::Undone(report))
    }

    async fn restore_saved_state(
        &self,
        user: &UserKey,
        saved: &SavedMemoryState,
        reembed_text: bool,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO memories (id, content, created_at, expires_at)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (id) DO UPDATE
             SET content = excluded.content, expires_at = excluded.expires_at",
        )
        .bind(&saved.id)
        .bind(&saved.content)
        .bind(saved.created_at)
        .bind(saved.expires_at)
        .execute(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM memory_meta WHERE memory_id = $1")
            .bind(&saved.id)
            .execute(&mut *tx)
            .await?;

        for (key, value) in &saved.meta {
            sqlx::query("INSERT INTO memory_meta (memory_id, key, value) VALUES ($1, $2, $3)")
                .bind(&saved.id)
                .bind(key)
                .bind(value)
                .execute(&mut *tx)
                .await?;
        }

        if reembed_text {
            sqlx::query("DELETE FROM memory_vectors WHERE memory_id = $1")
                .bind(&saved.id)
                .execute(&mut *tx)
                .await?;
        }

        if saved.observation.is_none() && !saved.observation_reviewed {
            sqlx::query("DELETE FROM memory_observations WHERE memory_id = $1")
                .bind(&saved.id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;

        if reembed_text && let Some(space) = self.memory_space(user).await? {
            let pair_refs: Vec<(&str, &str)> = saved
                .meta
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            let _ = self
                .embedding_for(user, async {
                    Ok(space
                        .store
                        .update(
                            &saved.id,
                            Some(&saved.content),
                            Some(&pair_refs),
                            Some(saved.expires_at),
                        )
                        .await?)
                })
                .await;
        }

        if saved.observation.is_some() || saved.observation_reviewed {
            let row = super::meta::row_from(saved.id.clone(), saved.content.clone(), &saved.meta);
            self.put_compacted_observation(user, &row, saved.observation.as_ref())
                .await?;
            if saved.observation_reviewed {
                sqlx::query("UPDATE memory_observations SET reviewed = true WHERE memory_id = $1")
                    .bind(&saved.id)
                    .execute(&self.pool)
                    .await?;
            }
        }

        Ok(())
    }

    /// Queues `job`, preempting an active automatic job when `job` is manual (caller must hold
    /// `improve_step` so no automatic batch is mid-flight). Returns `None` on conflict, or
    /// `Some(preempted_pending)` on success.
    pub(crate) async fn queue_improvement(
        &self,
        user: &UserKey,
        job: &Improvement,
    ) -> Result<Option<Vec<String>>> {
        self.space_row(user).await?;
        let mut tx = self.pool.begin().await?;
        let mut jobs = locked(&mut tx, user).await?;
        let mut preempted = Vec::new();

        if job.report.automatic {
            if jobs.iter().any(Improvement::active) {
                return Ok(None);
            }
        } else {
            if jobs
                .iter()
                .any(|existing| !existing.report.automatic && existing.active())
            {
                return Ok(None);
            }
            for existing in &mut jobs {
                if existing.report.automatic && existing.active() {
                    preempted.append(&mut existing.pending);
                    existing.report.status = Status::Completed;
                    existing.report.updated = Utc::now().to_rfc3339();
                }
            }
            jobs.retain(|old| {
                !(old.report.automatic
                    && old.changes.is_empty()
                    && old.report.relations + old.report.observations + old.report.skipped == 0)
            });
        }

        // Automatic passes must not push the last manual results out of history.
        let mut same = 0;
        jobs.retain(|old| {
            if old.report.automatic != job.report.automatic {
                return true;
            }
            same += 1;
            same < HISTORY
        });
        jobs.insert(0, job.clone());
        trim_undo_payloads(&mut jobs);
        write(&mut tx, user, &jobs).await?;
        tx.commit().await?;
        Ok(Some(preempted))
    }

    pub(crate) async fn pause_improvement(
        &self,
        user: &UserKey,
        id: Uuid,
        paused: bool,
    ) -> Result<Option<MemoryImprovement>> {
        let mut tx = self.pool.begin().await?;
        let mut jobs = locked(&mut tx, user).await?;
        if !paused && jobs.iter().any(Improvement::active) {
            return Ok(None);
        }
        let Some(index) = jobs
            .iter()
            .position(|j| j.report.id == id && !j.report.automatic)
        else {
            return Ok(None);
        };
        let mut job = jobs.remove(index);
        job.report.status = match (paused, job.report.status) {
            (true, Status::Queued) => Status::Paused,
            (true, Status::Running) => Status::Pausing,
            (false, Status::Failed | Status::Paused) => Status::Queued,
            _ => return Ok(None),
        };
        job.report.updated = Utc::now().to_rfc3339();
        let report = job.report.clone();
        jobs.insert(0, job);
        write(&mut tx, user, &jobs).await?;
        tx.commit().await?;
        Ok(Some(report))
    }

    pub(crate) async fn checkpoint_improvement(
        &self,
        user: &UserKey,
        job: &mut Improvement,
    ) -> Result<()> {
        ensure!(job.pending.len() <= super::MAX_ROWS, "too many memories");
        let mut tx = self.pool.begin().await?;
        job.checkpoint(&mut tx, user).await?;
        tx.commit().await?;
        Ok(())
    }
}
