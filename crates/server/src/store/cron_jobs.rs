//! The `crons` table as flashmind cron jobs; `user: None` sees all scheduled jobs except place and event routines.
//! Reminders left from group chats (`group_id` set) are never read.

use super::{LabelSource, Store, sessions::follow_routine_label};
use crate::{
    account::user::UserKey,
    routines::source_check::{CheckState, SourceCheck},
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use flashmind::cron::{CronJob, JobSchedule};
use serde_json::json;
use sqlx::{Row, postgres::PgRow, types::Json};
use uuid::Uuid;

pub(super) const COLUMNS: &str = "id, user_id, label, prompt, schedule, enabled, run_once, created_at, \
    last_run_at, chat_id::text AS session_id, kind, bot_id, fresh_thread";

/// A recurring cron job together with when its active schedule was last armed.
#[derive(Debug, Clone)]
pub(crate) struct ArmedCronJob {
    pub job: CronJob,
    pub armed_at: DateTime<Utc>,
}

/// A routine that wakes the agent with its prompt; the other kind is [`crate::routines::digest::DIGEST_KIND`].
const PROMPT_KIND: &str = "prompt";

pub(super) fn job_from(row: &PgRow) -> Result<CronJob> {
    let id: String = row.try_get("id")?;
    let user_id: String = row.try_get("user_id")?;
    let label: String = row.try_get("label")?;
    let session_id: Option<String> = row.try_get("session_id")?;
    let kind: String = row.try_get("kind")?;
    let bot_id: Option<String> = row.try_get("bot_id")?;
    Ok(CronJob {
        id: id.parse().unwrap_or_else(|_| Uuid::new_v4()),
        schedule: decode_schedule(row.try_get("schedule")?),
        task: row.try_get("prompt")?,
        enabled: row.try_get("enabled")?,
        once: row.try_get("run_once")?,
        metadata: json!({"user_id": user_id, "label": label, "session_id": session_id, "kind": kind, "bot_id": bot_id, "fresh_thread": row.try_get::<bool, _>("fresh_thread")?}),
        created_at: row.try_get("created_at")?,
        last_run: row.try_get("last_run_at")?,
    })
}

/// Reverses [`encode_schedule`].
pub(crate) fn decode_schedule(schedule: String) -> JobSchedule {
    match DateTime::parse_from_rfc3339(&schedule) {
        Ok(at) => JobSchedule::Once(at.with_timezone(&Utc)),
        Err(_) => JobSchedule::Cron(schedule),
    }
}

/// A one-off time as RFC 3339, anything else as a cron expression.
pub(crate) fn encode_schedule(schedule: &JobSchedule) -> String {
    match schedule {
        JobSchedule::Cron(expr) => expr.clone(),
        JobSchedule::Once(at) => at.to_rfc3339(),
        JobSchedule::OnWake { .. } => "on_wake".to_owned(),
    }
}

fn meta<'a>(job: &'a CronJob, key: &str) -> Option<&'a str> {
    job.metadata.get(key).and_then(|v| v.as_str())
}

/// How long a name taken from a routine's task is.
const TASK_LABEL_CHARS: usize = 40;

/// The start of the first line of `task`, the stand-in name of a routine made without one.
pub(crate) fn task_label(task: &str) -> String {
    let line = task.lines().map(str::trim).find(|line| !line.is_empty());
    let start: String = line.unwrap_or("").chars().take(TASK_LABEL_CHARS).collect();
    start.trim_end().to_owned()
}

/// The job's label, else [`task_label`], and where it came from.
fn label(job: &CronJob) -> (String, LabelSource) {
    match meta(job, "label")
        .map(str::trim)
        .filter(|label| !label.is_empty())
    {
        Some(label) => (label.to_owned(), LabelSource::Typed),
        None => (task_label(&job.task), LabelSource::Pending),
    }
}

/// A chat id kept in a job's metadata.
fn meta_chat(job: &CronJob, key: &str) -> Option<Uuid> {
    meta(job, key).and_then(|id| Uuid::parse_str(id).ok())
}

impl Store {
    pub(crate) async fn cron_jobs(&self, user: Option<&str>) -> Result<Vec<CronJob>> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM crons
             WHERE group_id IS NULL AND (($1::text IS NULL AND place_id IS NULL AND event_topic IS NULL) OR user_id=$1)
             ORDER BY created_at DESC"
        ))
        .bind(user)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(job_from).collect()
    }

    /// Enabled recurring scheduled jobs with their `armed_at` watermark, for misfire catch-up.
    pub(crate) async fn armed_recurring_cron_jobs(&self) -> Result<Vec<ArmedCronJob>> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS}, armed_at FROM crons
             WHERE enabled AND NOT run_once AND group_id IS NULL AND place_id IS NULL
               AND event_topic IS NULL
             ORDER BY created_at DESC"
        ))
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                Ok(ArmedCronJob {
                    job: job_from(row)?,
                    armed_at: row.try_get("armed_at")?,
                })
            })
            .collect()
    }

    pub(crate) async fn cron_job(&self, id: Uuid, user: Option<&str>) -> Result<Option<CronJob>> {
        let row = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM crons
             WHERE id=$1 AND group_id IS NULL AND ($2::text IS NULL OR user_id=$2)"
        ))
        .bind(id.to_string())
        .bind(user)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(job_from).transpose()
    }

    /// Saves `job`; chats named after it follow a new label.
    pub(crate) async fn upsert_cron_job(&self, job: &CronJob) -> Result<()> {
        let schedule = encode_schedule(&job.schedule);
        let user = meta(job, "user_id").unwrap_or("unknown");
        let id = job.id.to_string();
        let mut tx = self.pool.begin().await?;
        let (label, source) = label(job);
        let chat_id = meta_chat(job, "session_id").unwrap_or_else(Uuid::new_v4);
        // A typed label is saved as the job carries it. Any other label read back with the
        // job is not written over the stored one, which a generated name may have replaced
        // since. A new task needs a new name, unless the user typed it.
        let bot_id = meta(job, "bot_id");
        sqlx::query(
            "INSERT INTO crons (user_id, id, label, prompt, schedule, enabled, run_once,
                 created_at, last_run_at, chat_id, kind, label_source, bot_id, armed_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $8)
             ON CONFLICT (user_id, id) DO UPDATE SET
                 label=CASE WHEN crons.label = '' OR (crons.label_source = 'typed' AND $12 = 'typed')
                     THEN $3 ELSE crons.label END,
                 label_source=CASE WHEN crons.label_source <> 'typed' AND crons.prompt <> $4
                     THEN 'pending' ELSE crons.label_source END,
                 label_tried_at=CASE WHEN crons.label_source <> 'typed' AND crons.prompt <> $4
                     THEN NULL ELSE crons.label_tried_at END,
                 label_tries=CASE WHEN crons.label_source <> 'typed' AND crons.prompt <> $4
                     THEN 0 ELSE crons.label_tries END,
                 source_seen=CASE WHEN crons.prompt <> $4 THEN NULL ELSE crons.source_seen END,
                 prompt=$4, schedule=$5, enabled=$6, run_once=$7, last_run_at=$9,
                 armed_at=CASE WHEN (NOT crons.enabled AND $6) OR crons.schedule IS DISTINCT FROM $5
                     THEN now() ELSE crons.armed_at END,
                 chat_id=COALESCE(crons.chat_id, $10),
                 bot_id=COALESCE($13, crons.bot_id)",
        )
        .bind(user)
        .bind(&id)
        .bind(label)
        .bind(&job.task)
        .bind(schedule)
        .bind(job.enabled)
        .bind(job.once)
        .bind(job.created_at)
        .bind(job.last_run)
        .bind(chat_id)
        .bind(meta(job, "kind").unwrap_or(PROMPT_KIND))
        .bind(source.as_ref())
        .bind(bot_id)
        .execute(&mut *tx)
        .await?;

        let bumped = follow_routine_label(&mut tx, user, &id).await?;
        tx.commit().await?;
        self.announce(&bumped);
        Ok(())
    }

    /// Records that job `id` ran at `at`; false when the job is gone (never recreated).
    pub(crate) async fn record_cron_run(
        &self,
        id: Uuid,
        at: Option<DateTime<Utc>>,
    ) -> Result<bool> {
        let updated = sqlx::query("UPDATE crons SET last_run_at=$2 WHERE id=$1")
            .bind(id.to_string())
            .bind(at)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(updated > 0)
    }

    /// The chat job `id` replies in: its existing one, or `session` from now on. `None` when the job is gone.
    pub(crate) async fn claim_cron_session(&self, id: Uuid, session: Uuid) -> Result<Option<Uuid>> {
        Ok(sqlx::query_scalar(
            "UPDATE crons SET chat_id=COALESCE(chat_id, $2) WHERE id=$1 RETURNING chat_id",
        )
        .bind(id.to_string())
        .bind(session)
        .fetch_optional(&self.pool)
        .await?
        .flatten())
    }

    pub(crate) async fn delete_cron_job(&self, id: Uuid, user: Option<&str>) -> Result<bool> {
        let deleted = sqlx::query(
            "DELETE FROM crons
                 WHERE id=$1 AND ($2::text IS NULL OR (user_id=$2 AND group_id IS NULL))",
        )
        .bind(id.to_string())
        .bind(user)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(deleted > 0)
    }

    /// Lets a call with `token` start job `id` early.
    pub(crate) async fn set_wake_token(&self, id: Uuid, token: &str) -> Result<()> {
        sqlx::query("UPDATE crons SET wake_token=$2 WHERE id=$1")
            .bind(id.to_string())
            .bind(token)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The enabled job `token` starts, which no later call finds.
    pub(crate) async fn take_wake_token(&self, token: &str) -> Result<Option<CronJob>> {
        let row = sqlx::query(&format!(
            "UPDATE crons SET wake_token=NULL
             WHERE wake_token=$1 AND enabled AND group_id IS NULL
             RETURNING {COLUMNS}"
        ))
        .bind(token)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(job_from).transpose()
    }

    /// The read routine `id` makes before its agent starts, if it has one.
    pub(crate) async fn source_check(
        &self,
        user: &UserKey,
        id: Uuid,
    ) -> Result<Option<CheckState>> {
        let row = sqlx::query(
            "SELECT source_check, source_seen, source_run_at FROM crons
             WHERE user_id=$1 AND id=$2 AND source_check IS NOT NULL",
        )
        .bind(user.as_ref())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|row| {
            let Json(check) = row.try_get("source_check")?;
            Ok(CheckState {
                check,
                seen: row.try_get("source_seen")?,
                run_at: row.try_get("source_run_at")?,
            })
        })
        .transpose()
    }

    /// Sets or clears the read of routine `id`; false when the user has no such scheduled routine.
    pub(crate) async fn set_source_check(
        &self,
        user: &UserKey,
        id: Uuid,
        check: Option<&SourceCheck>,
    ) -> Result<bool> {
        let set = sqlx::query(
            "UPDATE crons SET source_check=$3, source_seen=NULL, source_run_at=NULL
             WHERE user_id=$1 AND id=$2 AND group_id IS NULL AND NOT run_once AND kind=$4
               AND place_id IS NULL AND event_topic IS NULL",
        )
        .bind(user.as_ref())
        .bind(id.to_string())
        .bind(check.map(Json))
        .bind(PROMPT_KIND)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(set > 0)
    }

    /// Whether the runs of routine `id` start without their chat's earlier messages.
    pub(crate) async fn starts_fresh(&self, user: &UserKey, id: &str) -> Result<bool> {
        let fresh = sqlx::query_scalar("SELECT starts_fresh FROM crons WHERE user_id=$1 AND id=$2")
            .bind(user.as_ref())
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(fresh.unwrap_or(false))
    }

    /// Sets whether the runs of routine `id` start without their chat's earlier messages; false
    /// when the user has no such repeating routine.
    pub(crate) async fn set_starts_fresh(
        &self,
        user: &UserKey,
        id: Uuid,
        fresh: bool,
    ) -> Result<bool> {
        let set = sqlx::query(
            "UPDATE crons SET starts_fresh=$3
             WHERE user_id=$1 AND id=$2 AND group_id IS NULL AND NOT run_once
               AND event_topic IS NULL",
        )
        .bind(user.as_ref())
        .bind(id.to_string())
        .bind(fresh)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(set > 0)
    }

    /// Keeps `seen`, the hash of what routine `id` read, for the run that just started.
    pub(crate) async fn source_seen(&self, user: &UserKey, id: Uuid, seen: &str) -> Result<()> {
        sqlx::query(
            "UPDATE crons SET source_seen=$3, source_run_at=now() WHERE user_id=$1 AND id=$2",
        )
        .bind(user.as_ref())
        .bind(id.to_string())
        .bind(seen)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
