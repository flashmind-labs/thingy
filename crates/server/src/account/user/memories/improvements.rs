//! One worker per user. Manual passes keep going between visits and resume after restart.
//! Between them it indexes each written memory once.
use super::User;
use crate::{
    app::App,
    lock,
    memory::{
        memories::graph::{self, Batch},
        starters::background_paused,
    },
    protocol::{ApiError, ImprovementStatus as Status, MemoryImprovement},
    store::{Improvement, MAX_MEMORY_ROWS, MemoryRow, ObservationWrite},
};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeSet, HashSet},
    sync::Arc,
};
use uuid::Uuid;

/// Most memories one indexing batch reads.
const BATCH: usize = 16;

/// What waits to be indexed. Not kept across restarts.
#[derive(Default)]
pub(crate) struct IndexQueue {
    /// Memories written and not yet tried.
    written: BTreeSet<String>,
    /// Memory keeper runs under way, which index what they write themselves.
    holds: usize,
    /// The embedding model may have changed, so stored vectors need rebuilding.
    stale: bool,
}

impl IndexQueue {
    fn waiting(&self) -> bool {
        self.stale || (self.holds == 0 && !self.written.is_empty())
    }
}

/// Holds indexing back until dropped.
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
        if ids.is_empty() || ids.len() > MAX_MEMORY_ROWS || ids.iter().any(|id| id.len() > 100) {
            return Err(ApiError::bad_request("Choose a valid set of memories."));
        }

        let pending = self.store.improvable(&self.key, ids).await?;
        if pending.is_empty() {
            return Err(ApiError::bad_request(
                "No eligible memories. Refresh and try again.",
            ));
        }

        let job = Improvement::new(pending, false, sources)?;
        if !self.store.queue_improvement(&self.key, &job).await? {
            return Err(conflict());
        }

        // The job covers these, with the lookups the user asked for.
        lock(&self.index_queue)
            .written
            .retain(|id| !job.pending.contains(id));
        self.improvement_ready.notify_one();
        Ok(job.report)
    }

    pub(crate) async fn pause_improvement(
        &self,
        id: Uuid,
        paused: bool,
    ) -> Result<MemoryImprovement, ApiError> {
        let report = self
            .store
            .pause_improvement(&self.key, id, paused)
            .await?
            .ok_or_else(conflict)?;
        self.improvement_ready.notify_one();
        Ok(report)
    }

    /// Does one step of the active job, or else of what was written since.
    pub(crate) async fn improve_next(&self, app: &App) -> Result<()> {
        let active = self
            .store
            .improvements(&self.key)
            .await?
            .into_iter()
            .find(Improvement::active);
        let Some(mut job) = active else {
            return self.index_queued(app).await;
        };
        {
            if job.report.status == Status::Pausing {
                job.report.status = Status::Paused;
                return self.store.checkpoint_improvement(&self.key, &mut job).await;
            }
            let ids: Vec<_> = job.pending.iter().take(16).cloned().collect();
            let eligible = self.store.improvable(&self.key, &ids).await?;
            let mut rows = self.memories_by_ids(&eligible).await?;
            let live: HashSet<_> = rows.iter().map(|row| row.id.as_str()).collect();
            for id in &ids {
                if !live.contains(id.as_str()) {
                    job.pending.retain(|pending| pending != id);
                    job.report.skipped += 1;
                    job.event("Skipped, reviewed or no longer available", Some(id.clone()));
                }
            }
            if let Some(first) = rows.first() {
                let scope = first.scope.clone();
                rows.retain(|row| row.scope == scope);
                self.improve_batch(app, job, rows).await?;
            } else {
                self.store
                    .checkpoint_improvement(&self.key, &mut job)
                    .await?;
                self.improvement_ready.notify_one();
            }
        }

        // The job may just have ended, with writes waiting for it.
        if lock(&self.index_queue).waiting() {
            self.improvement_ready.notify_one();
        }

        Ok(())
    }

    /// Indexes one batch of written memories. A memory the model fails on is not
    /// queued again, so it costs one run.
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
                .take(BATCH)
                .collect()
        };

        if !ids.is_empty() {
            let mut rows = self.store.unindexed(&self.key, &ids).await?;

            // One scope per call; the others go back.
            if let Some(scope) = rows.first().map(|row| row.scope.clone()) {
                let (batch, later): (Vec<_>, Vec<_>) =
                    rows.into_iter().partition(|row| row.scope == scope);
                lock(&self.index_queue)
                    .written
                    .extend(later.into_iter().map(|row| row.id));
                rows = batch;

                let ids: Vec<_> = rows.iter().map(|row| row.id.clone()).collect();

                if self.automatic_improvement(app, rows).await?.is_none() {
                    // A job started meanwhile; it runs first.
                    lock(&self.index_queue).written.extend(ids);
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
        let job = Improvement::new(rows.iter().map(|row| row.id.clone()).collect(), true, false)?;
        if !self.store.queue_improvement(&self.key, &job).await? {
            return Ok(None);
        }
        self.improve_batch(app, job, rows).await.map(Some)
    }

    async fn improve_batch(
        &self,
        app: &App,
        mut job: Improvement,
        rows: Vec<MemoryRow>,
    ) -> Result<usize> {
        job.report.status = Status::Running;
        job.report.batches += 1;
        job.event(format!("Checking {} memories", rows.len()), None);
        self.store
            .checkpoint_improvement(&self.key, &mut job)
            .await?;
        if !job.active() {
            return Ok(0);
        }

        let result = self.run_improvement(app, &mut job, rows).await;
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
        rows: Vec<MemoryRow>,
    ) -> Result<usize> {
        let known = self.store.known_observations(&self.key, &rows).await?;
        let batch = Arc::new(Batch::new(rows, known)?);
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
        let result = app
            .annotate_memories(self.id(), batch.clone(), &self.stopped, tools)
            .await;
        batch.add_activity(&mut job.report);
        let edits = batch.take_edits();

        if edits.is_empty() {
            result?;
            job.fail("The agent returned no usable results for this batch.");
            self.store.checkpoint_improvement(&self.key, job).await?;
            return Ok(0);
        }

        // Failed writes roll back both the edits and the progress counters.
        let mut next = job.clone();
        let saved = self
            .store
            .save_observations(&self.key, edits, ObservationWrite::Improve(&mut next))
            .await?;
        *job = next;
        self.note_indexed(saved.len()).await;
        Ok(saved.len())
    }
}

fn conflict() -> ApiError {
    ApiError::Conflict {
        message: "The active memory run changed. Refresh and try again.".into(),
    }
}
