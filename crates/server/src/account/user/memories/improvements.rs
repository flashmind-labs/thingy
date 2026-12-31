//! One unified memory worker per user: clusters related memories, consolidates fragments and logs,
//! prunes unused clutter, indexes entity relations, and supports run-level undo.

use super::User;
use crate::{
    app::App,
    lock,
    memory::{
        memories::{
            CLOSEST_PER_SEED, CURATED_SEEDS, LOG_IDLE, MAX_CURATED,
            graph::{self, Batch, ClusterItem, CompactOp},
        },
        starters::background_paused,
    },
    protocol::{AgentAction, AgentName, ApiError, ImprovementStatus as Status, MemoryImprovement},
    store::{Improvement, MAX_MEMORY_ROWS, MemoryRow, Scope, UndoOutcome},
};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};
use uuid::Uuid;

/// Most memories one cluster compaction batch reads.
const CLUSTER: usize = 20;
/// Existing neighbors pulled beside newly written memories so fragments fold immediately.
const AUTO_NEIGHBORS: usize = 6;

/// What waits for incremental background compaction. Not kept across restarts.
#[derive(Default)]
pub(crate) struct IndexQueue {
    /// Memories written and not yet compacted.
    written: BTreeSet<String>,
    /// Memory keeper runs under way, which finish writing before compaction starts.
    holds: usize,
    /// The embedding model may have changed, so stored observation vectors need rebuilding.
    stale: bool,
}

impl IndexQueue {
    fn waiting(&self) -> bool {
        self.stale || (self.holds == 0 && !self.written.is_empty())
    }
}

/// Holds background compaction back until dropped.
pub(crate) struct IndexHold(Arc<User>);

impl Drop for IndexHold {
    fn drop(&mut self) {
        lock(&self.0.index_queue).holds -= 1;
        self.0.improvement_ready.notify_one();
    }
}

impl User {
    pub(crate) fn queue_indexing(&self, id: &str) {
        lock(&self.index_queue).written.insert(id.to_owned());
        self.improvement_ready.notify_one();
    }

    pub(crate) fn hold_indexing(self: &Arc<Self>) -> IndexHold {
        lock(&self.index_queue).holds += 1;
        IndexHold(self.clone())
    }

    pub(crate) fn refresh_index(&self) {
        lock(&self.index_queue).stale = true;
        self.improvement_ready.notify_one();
    }

    pub(crate) async fn memory_improvements(&self) -> Result<Vec<MemoryImprovement>> {
        self.require_entity_graph("memory improvement runs").await?;
        let mut reports: Vec<_> = self
            .store
            .improvements(&self.key)
            .await?
            .into_iter()
            .map(|job| job.report)
            .collect();
        if let Some((id, batch)) = lock(&self.improvement_batch).as_ref()
            && let Some(batch) = batch.upgrade()
            && let Some(report) = reports.iter_mut().find(|r| r.id == *id)
        {
            batch.add_activity(report);
            if let Some(prepared) = batch.prepared() {
                let position = report
                    .activity
                    .partition_point(|event| event.at <= prepared.at);
                report.activity.insert(position, prepared);
            }
        }
        Ok(reports)
    }

    pub(crate) async fn start_improvement(
        &self,
        ids: &[String],
        sources: bool,
    ) -> Result<MemoryImprovement, ApiError> {
        self.require_entity_graph("memory improvement runs")
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        if ids.is_empty() || ids.len() > MAX_MEMORY_ROWS || ids.iter().any(|id| id.len() > 100) {
            return Err(ApiError::bad_request("Choose a valid set of memories."));
        }

        let _permit = self.improve_step.acquire().await.map_err(|_| conflict())?;
        let pending = self.store.improvable(&self.key, ids).await?;
        if pending.is_empty() {
            return Err(ApiError::bad_request(
                "No eligible memories. Refresh and try again.",
            ));
        }

        let job = Improvement::new(pending, false, sources)?;
        let Some(preempted) = self.store.queue_improvement(&self.key, &job).await? else {
            return Err(conflict());
        };

        {
            let mut queue = lock(&self.index_queue);
            queue.written.extend(preempted);
            queue.written.retain(|id| !job.pending.contains(id));
        }
        self.improvement_ready.notify_one();
        Ok(job.report)
    }

    pub(crate) async fn pause_improvement(
        &self,
        id: Uuid,
        paused: bool,
    ) -> Result<MemoryImprovement, ApiError> {
        self.require_entity_graph("memory improvement runs")
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        let report = self
            .store
            .pause_improvement(&self.key, id, paused)
            .await?
            .ok_or_else(conflict)?;
        self.improvement_ready.notify_one();
        Ok(report)
    }

    pub(crate) async fn undo_improvement(&self, id: Uuid) -> Result<MemoryImprovement, ApiError> {
        self.require_entity_graph("memory improvement runs")
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        match self.store.undo_improvement(&self.key, id).await? {
            UndoOutcome::Undone(report) => {
                let _ = self.store.stale_profile_curation(&self.key).await;
                Ok(report)
            }
            UndoOutcome::NotFound => Err(ApiError::NotFound {}),
            UndoOutcome::Conflict(message) => Err(ApiError::Conflict {
                message: message.into(),
            }),
        }
    }

    /// Queues periodic background compaction for unfiled rows, idle action logs, ended items,
    /// and crowded scopes when no job is running.
    pub(crate) async fn sweep_compactions(&self) -> Result<()> {
        if background_paused()
            || !self
                .memory_capabilities()
                .await
                .is_ok_and(|cap| cap.entity_graph)
        {
            return Ok(());
        }
        if self
            .store
            .improvements(&self.key)
            .await?
            .iter()
            .any(Improvement::active)
        {
            return Ok(());
        }

        let today = self.today().await;
        let idle_before = Utc::now() - LOG_IDLE;
        let due = self
            .store
            .due_for_compaction(&self.key, today, idle_before)
            .await?;
        if due.is_empty() {
            return Ok(());
        }

        let job = Improvement::new(due, true, false)?;
        if self
            .store
            .queue_improvement(&self.key, &job)
            .await?
            .is_some()
        {
            self.improvement_ready.notify_one();
        }
        Ok(())
    }

    /// Does one cluster step of the active job, or else compacts newly written memories.
    pub(crate) async fn improve_next(&self, app: &App) -> Result<()> {
        if !self
            .memory_capabilities()
            .await
            .is_ok_and(|cap| cap.entity_graph)
        {
            return Ok(());
        }

        let _permit = self.improve_step.acquire().await?;
        self.improve_next_locked(app).await
    }

    async fn improve_next_locked(&self, app: &App) -> Result<()> {
        let active = self
            .store
            .improvements(&self.key)
            .await?
            .into_iter()
            .find(Improvement::active);
        let Some(mut job) = active else {
            return self.index_queued(app).await;
        };

        if job.report.status == Status::Pausing {
            job.report.status = Status::Paused;
            return self.store.checkpoint_improvement(&self.key, &mut job).await;
        }

        let zone = self.zone().await;
        let cluster = self
            .store
            .next_cluster(&self.key, &mut job, CLUSTER, zone)
            .await?;

        if !cluster.is_empty() {
            self.improve_batch(app, job, cluster).await?;
        } else {
            self.store
                .checkpoint_improvement(&self.key, &mut job)
                .await?;
            self.improvement_ready.notify_one();
        }

        if lock(&self.index_queue).waiting() {
            self.improvement_ready.notify_one();
        }

        Ok(())
    }

    /// Compacts one cluster of newly written memories beside their closest existing neighbors.
    async fn index_queued(&self, app: &App) -> Result<()> {
        if std::mem::take(&mut lock(&self.index_queue).stale) {
            while self.store.refresh_observations(&self.key).await? > 0 {}
        }

        if background_paused() {
            return Ok(());
        }

        let ids: Vec<String> = {
            let mut queue = lock(&self.index_queue);

            if queue.holds > 0 {
                return Ok(());
            }

            std::iter::from_fn(|| queue.written.pop_first())
                .take(CLUSTER - AUTO_NEIGHBORS)
                .collect()
        };

        if !ids.is_empty() {
            let mut rows = self.store.unindexed(&self.key, &ids).await?;

            if let Some(scope) = rows.first().map(|row| row.scope.clone()) {
                let (batch, later): (Vec<_>, Vec<_>) =
                    rows.into_iter().partition(|row| row.scope == scope);
                lock(&self.index_queue)
                    .written
                    .extend(later.into_iter().map(|row| row.id));
                rows = batch;

                let seed_ids: Vec<_> = rows.iter().map(|row| row.id.clone()).collect();
                let cluster = self
                    .store
                    .expand_with_neighbors(&self.key, rows, AUTO_NEIGHBORS)
                    .await?;

                if self.automatic_compaction(app, cluster).await?.is_none() {
                    lock(&self.index_queue).written.extend(seed_ids);
                }
            }
        }

        if lock(&self.index_queue).waiting() {
            self.improvement_ready.notify_one();
        }

        Ok(())
    }

    pub(super) async fn automatic_improvement(
        &self,
        app: &App,
        rows: Vec<MemoryRow>,
    ) -> Result<Option<usize>> {
        let _permit = self.improve_step.acquire().await?;
        let cluster = self.store.expand_with_neighbors(&self.key, rows, 0).await?;
        self.automatic_compaction(app, cluster).await
    }

    async fn automatic_compaction(
        &self,
        app: &App,
        cluster: Vec<ClusterItem>,
    ) -> Result<Option<usize>> {
        if cluster.is_empty() {
            return Ok(Some(0));
        }
        let job = Improvement::new(
            cluster.iter().map(|item| item.row.id.clone()).collect(),
            true,
            false,
        )?;
        if self
            .store
            .queue_improvement(&self.key, &job)
            .await?
            .is_none()
        {
            return Ok(None);
        }
        self.improve_batch(app, job, cluster).await.map(Some)
    }

    async fn improve_batch(
        &self,
        app: &App,
        mut job: Improvement,
        cluster: Vec<ClusterItem>,
    ) -> Result<usize> {
        job.report.status = Status::Running;
        job.report.batches += 1;
        job.event(format!("Consolidating {} memories", cluster.len()), None);
        self.store
            .checkpoint_improvement(&self.key, &mut job)
            .await?;
        if !job.active() {
            return Ok(0);
        }

        let result = self.run_improvement(app, &mut job, cluster).await;
        *lock(&self.improvement_batch) = None;
        match result {
            Ok(saved) => {
                if job.active() {
                    self.improvement_ready.notify_one();
                }
                Ok(saved)
            }
            Err(error) => {
                job.fail("Could not finish this batch. Saved batches are safe.");
                self.store
                    .checkpoint_improvement(&self.key, &mut job)
                    .await?;
                Err(error)
            }
        }
    }

    async fn run_improvement(
        &self,
        app: &App,
        job: &mut Improvement,
        cluster: Vec<ClusterItem>,
    ) -> Result<usize> {
        let rows: Vec<MemoryRow> = cluster.iter().map(|item| item.row.clone()).collect();
        let known = self.store.known_observations(&self.key, &rows).await?;
        let today = self.today().await;
        let zone = self.zone().await;
        let batch = Arc::new(Batch::for_compaction(cluster, known, today, zone)?);
        *lock(&self.improvement_batch) = Some((job.report.id, Arc::downgrade(&batch)));
        let tools = if job.report.automatic {
            Vec::new()
        } else {
            graph::lookups(
                self.me.upgrade().context("account stopped")?,
                &batch,
                job.report.sources,
            )
            .await
        };
        let automatic = job.report.automatic;
        let result = app
            .compact_memories(
                self.id(),
                batch.clone(),
                today,
                automatic,
                &self.stopped,
                tools,
            )
            .await;
        batch.add_activity(&mut job.report);
        let mut ops = batch.take_compactions();

        if ops.is_empty() {
            result?;
            if automatic {
                // An incremental background run where the model left everything alone completes cleanly.
                ops = rows
                    .into_iter()
                    .map(|row| CompactOp::Unchanged { row: Box::new(row) })
                    .collect();
            } else {
                job.fail("The agent returned no usable results for this batch.");
                self.store.checkpoint_improvement(&self.key, job).await?;
                return Ok(0);
            }
        }

        let mut next = job.clone();
        let saved = self
            .store
            .apply_compaction(&self.key, ops, &mut next)
            .await?;
        *job = next;
        let mutated = usize::try_from(job.report.folded + job.report.pruned).unwrap_or(0);
        if mutated > 0 {
            let _ = self.store.stale_profile_curation(&self.key).await;
        }
        self.note_indexed(saved.len()).await;
        Ok(saved.len())
    }

    /// Runs one bounded consolidation pass over `scope` (prioritizing core, oldest-unchecked,
    /// and their closest vector neighbors, up to `MAX_CURATED`), recording an undoable
    /// `Improvement` run and returning how many memories changed.
    pub async fn compact_scope(&self, app: &App, scope: &Scope) -> Result<usize> {
        self.require_entity_graph("memory improvement runs").await?;
        let scope_rows: Vec<MemoryRow> = self
            .memory_rows()
            .await?
            .into_iter()
            .filter(|r| &r.scope == scope)
            .collect();
        let all_ids: Vec<String> = scope_rows.iter().map(|r| r.id.clone()).collect();
        let eligible: HashSet<String> = self
            .store
            .improvable(&self.key, &all_ids)
            .await?
            .into_iter()
            .collect();
        if eligible.is_empty() {
            return Ok(0);
        }

        let rows: Vec<MemoryRow> = scope_rows
            .into_iter()
            .filter(|r| eligible.contains(&r.id))
            .collect();
        let batch_rows = self.prioritized_scope_batch(rows).await?;
        let checked_ids: Vec<String> = batch_rows.iter().map(|r| r.id.clone()).collect();
        if checked_ids.is_empty() {
            return Ok(0);
        }

        let report = self.run_sync_compaction(app, checked_ids.clone()).await?;
        let refs: Vec<&str> = checked_ids.iter().map(String::as_str).collect();
        self.store.mark_checked(&self.key, &refs).await?;
        Ok(compaction_change_count(&report))
    }

    /// Consolidates all eligible memories across every scope of this user in one reversible
    /// `Improvement` run, waiting until completion and returning its report.
    pub async fn compact_all_memories(&self, app: &App) -> Result<MemoryImprovement> {
        self.require_entity_graph("memory improvement runs").await?;
        let all_ids: Vec<String> = self
            .memory_rows()
            .await?
            .into_iter()
            .map(|r| r.id)
            .collect();
        let eligible = self.store.improvable(&self.key, &all_ids).await?;
        if eligible.is_empty() {
            let empty = Improvement::new(Vec::new(), false, false)?;
            return Ok(MemoryImprovement {
                status: Status::Completed,
                ..empty.report
            });
        }
        self.run_sync_compaction(app, eligible).await
    }

    async fn run_sync_compaction(
        &self,
        app: &App,
        pending: Vec<String>,
    ) -> Result<MemoryImprovement> {
        let job = Improvement::new(pending, false, false)?;
        let queued = {
            let _permit = self.improve_step.acquire().await?;
            if let Some(preempted) = self.store.queue_improvement(&self.key, &job).await? {
                let mut queue = lock(&self.index_queue);
                queue.written.extend(preempted);
                queue.written.retain(|id| !job.pending.contains(id));
                true
            } else {
                false
            }
        };
        ensure!(queued, "another memory improvement run is already active");

        let run_id = job.report.id;
        loop {
            let current = self
                .store
                .improvements(&self.key)
                .await?
                .into_iter()
                .find(|j| j.report.id == run_id)
                .context("compaction run disappeared")?;
            if !current.active() {
                if current.report.folded + current.report.pruned > 0 {
                    let detail = format!(
                        "{} folded, {} pruned",
                        current.report.folded, current.report.pruned
                    );
                    self.note(
                        AgentName::MemoryCuration,
                        AgentAction::MemoriesCurated,
                        None,
                        Some(&detail),
                    )
                    .await;
                }
                return Ok(current.report);
            }
            self.improve_next(app).await?;
        }
    }

    async fn prioritized_scope_batch(&self, rows: Vec<MemoryRow>) -> Result<Vec<MemoryRow>> {
        if rows.len() <= MAX_CURATED {
            return Ok(rows);
        }

        let checks = self.store.memory_checks(&self.key).await?;
        let read_at = |row: &MemoryRow| -> Option<DateTime<Utc>> {
            checks
                .get(&row.id)
                .copied()
                .filter(|read| row.changed_at().is_none_or(|changed| changed <= *read))
        };
        let mut waiting: Vec<(Option<DateTime<Utc>>, &str)> = rows
            .iter()
            .map(|row| (read_at(row), row.id.as_str()))
            .collect();
        waiting.sort_by_key(|(read, _)| *read);
        let waiting: Vec<&str> = waiting.into_iter().map(|(_, id)| id).collect();
        let seeds = &waiting[..waiting.len().min(CURATED_SEEDS)];
        let all: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        let close = self
            .store
            .closest_among(&self.key, seeds, &all, CLOSEST_PER_SEED)
            .await?;

        let core = rows
            .iter()
            .filter(|row| row.core)
            .map(|row| row.id.as_str());
        let mut picked: HashSet<&str> = HashSet::new();

        for id in core
            .chain(seeds.iter().copied())
            .chain(close.iter().map(String::as_str))
            .chain(waiting.iter().copied())
        {
            if picked.len() == MAX_CURATED {
                break;
            }
            picked.insert(id);
        }

        let by_id: HashMap<&str, &MemoryRow> = rows.iter().map(|r| (r.id.as_str(), r)).collect();
        Ok(picked
            .into_iter()
            .filter_map(|id| by_id.get(id).copied().cloned())
            .collect())
    }
}

pub(crate) fn compaction_change_count(report: &MemoryImprovement) -> usize {
    usize::try_from(report.folded + report.pruned).unwrap_or(0)
        + report
            .activity
            .iter()
            .filter(|e| e.message == "Tightened memory card")
            .count()
}

fn conflict() -> ApiError {
    ApiError::Conflict {
        message: "The active memory run changed. Refresh and try again.".into(),
    }
}
