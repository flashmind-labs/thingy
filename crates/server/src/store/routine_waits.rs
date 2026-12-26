//! Routine runs waiting for the user to do something.

use super::Store;
use crate::{account::user::UserKey, routines::waits::WaitFor};
use anyhow::Result;
use chrono::{DateTime, Utc};
use sqlx::{Row, postgres::PgRow};
use uuid::Uuid;

/// What one run left to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoutineWait {
    pub id: Uuid,
    pub routine: Uuid,
    pub chat: Uuid,
    pub label: String,
    /// The task the run was given.
    pub task: String,
    pub bot_id: Option<String>,
    /// Its routine was already gone or paused when it ran, so it continues without it.
    pub stands_alone: bool,
    pub left_to_do: String,
    pub created_at: DateTime<Utc>,
}

fn wait_from(row: &PgRow) -> Result<RoutineWait> {
    Ok(RoutineWait {
        id: row.try_get("id")?,
        routine: row.try_get("cron_id")?,
        chat: row.try_get("chat_id")?,
        label: row.try_get("label")?,
        task: row.try_get("task")?,
        bot_id: row.try_get("bot_id")?,
        stands_alone: row.try_get("stands_alone")?,
        left_to_do: row.try_get("left_to_do")?,
        created_at: row.try_get("created_at")?,
    })
}

impl Store {
    pub(crate) async fn add_routine_wait(
        &self,
        user: &UserKey,
        until: WaitFor,
        wait: &RoutineWait,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO routine_waits (id, user_id, cron_id, chat_id, wait_for, label, task,
                 bot_id, stands_alone, left_to_do, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(wait.id)
        .bind(user.as_ref())
        .bind(wait.routine)
        .bind(wait.chat)
        .bind(until.as_ref())
        .bind(&wait.label)
        .bind(&wait.task)
        .bind(&wait.bot_id)
        .bind(wait.stands_alone)
        .bind(&wait.left_to_do)
        .bind(wait.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The routines of `user` with a run waiting for `until`.
    pub(crate) async fn waiting_routines(
        &self,
        user: &UserKey,
        until: WaitFor,
    ) -> Result<Vec<Uuid>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT cron_id FROM routine_waits WHERE user_id=$1 AND wait_for=$2",
        )
        .bind(user.as_ref())
        .bind(until.as_ref())
        .fetch_all(&self.pool)
        .await?)
    }

    /// The waits of `routine` for `until`, oldest first.
    pub(crate) async fn routine_waits(
        &self,
        user: &UserKey,
        until: WaitFor,
        routine: Uuid,
    ) -> Result<Vec<RoutineWait>> {
        let rows = sqlx::query(
            "SELECT id, cron_id, chat_id, label, task, bot_id, stands_alone, left_to_do, created_at
             FROM routine_waits WHERE user_id=$1 AND wait_for=$2 AND cron_id=$3
             ORDER BY created_at, id",
        )
        .bind(user.as_ref())
        .bind(until.as_ref())
        .bind(routine)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(wait_from).collect()
    }

    pub(crate) async fn delete_routine_waits(
        &self,
        user: &UserKey,
        waits: &[RoutineWait],
    ) -> Result<()> {
        let ids: Vec<Uuid> = waits.iter().map(|wait| wait.id).collect();
        sqlx::query("DELETE FROM routine_waits WHERE user_id=$1 AND id = ANY($2)")
            .bind(user.as_ref())
            .bind(ids)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
