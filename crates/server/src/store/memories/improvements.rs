//! Durable work and history for the user's relationship worker. No source text is archived.
use super::Store;
use crate::{
    account::user::UserKey,
    protocol::{ImprovementEvent, ImprovementStatus as Status, MemoryImprovement},
};
use anyhow::{Result, ensure};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, types::Json};
use uuid::Uuid;

const HISTORY: usize = 6;
const ACTIVITY: usize = 50;

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Improvement {
    pub report: MemoryImprovement,
    pub pending: Vec<String>,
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
                batches: 0,
                activity: Vec::new(),
            },
            pending,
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

    pub(super) fn record(
        &mut self,
        id: &str,
        item: Option<&crate::memory::memories::graph::Observation>,
    ) {
        let message = match item {
            Some(o) if o.ids().len() == 2 => {
                self.report.relations += 1;
                "Saved relationship"
            }
            Some(_) => {
                self.report.observations += 1;
                "Saved search topic"
            }
            None => {
                self.report.skipped += 1;
                "Skipped, no useful link"
            }
        };
        self.pending.retain(|pending| pending != id);
        self.event(message, Some(id.to_owned()));
    }

    /// Checkpoint outcomes in the transaction that wrote the observations. Honor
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
        self.report.updated = Utc::now().to_rfc3339();
        let activity = &mut self.report.activity;
        activity.drain(..activity.len().saturating_sub(ACTIVITY));
        current.clone_from(self);
        write(tx, user, &jobs).await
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

    /// Recheck eligibility between batches so reviews, edits and deletions win.
    pub(crate) async fn improvable(&self, user: &UserKey, ids: &[String]) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT m.id FROM memories m
             JOIN memory_meta u ON u.memory_id=m.id AND u.key='user' AND u.value=$1
             LEFT JOIN memory_meta s ON s.memory_id=m.id AND s.key='scope'
             LEFT JOIN memory_meta k ON k.memory_id=m.id AND k.key='kind'
             LEFT JOIN memory_observations o ON o.memory_id=m.id
             WHERE m.id=ANY($2) AND o.reviewed IS NOT TRUE
               AND coalesce(k.value,'fact') NOT IN ('action','event')
               AND (m.expires_at IS NULL OR m.expires_at > extract(epoch FROM now()))
             ORDER BY s.value,m.created_at DESC,m.id",
        )
        .bind(user.as_ref())
        .bind(ids)
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn queue_improvement(
        &self,
        user: &UserKey,
        job: &Improvement,
    ) -> Result<bool> {
        self.memory_space(user).await?;
        let mut tx = self.pool.begin().await?;
        let mut jobs = locked(&mut tx, user).await?;

        if jobs.iter().any(Improvement::active) {
            return Ok(false);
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
        write(&mut tx, user, &jobs).await?;
        tx.commit().await?;
        Ok(true)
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
