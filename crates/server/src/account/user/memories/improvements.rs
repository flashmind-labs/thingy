//! One worker per user. Manual passes keep going between visits and resume after restart.
use super::User;
use crate::{
    app::App,
    lock,
    memory::memories::graph::{self, Batch},
    protocol::{ApiError, ImprovementStatus as Status, MemoryImprovement},
    store::{Improvement, MAX_MEMORY_ROWS, MemoryRow, ObservationWrite},
};
use anyhow::{Context, Result};
use std::{collections::HashSet, sync::Arc};
use uuid::Uuid;

impl User {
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

    pub(crate) async fn improve_next(&self, app: &App, automatic: bool) -> Result<()> {
        let active = self
            .store
            .improvements(&self.key)
            .await?
            .into_iter()
            .find(Improvement::active);
        if let Some(mut job) = active {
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
        } else if automatic {
            self.index_observations(app).await?;
        }
        Ok(())
    }

    pub(super) async fn automatic_improvement(
        &self,
        app: &App,
        rows: Vec<MemoryRow>,
    ) -> Result<usize> {
        let job = Improvement::new(rows.iter().map(|row| row.id.clone()).collect(), true, false)?;
        if !self.store.queue_improvement(&self.key, &job).await? {
            return Ok(0);
        }
        self.improve_batch(app, job, rows).await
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
