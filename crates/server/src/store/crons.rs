//! The user's routines as the phone lists and edits them.

use super::{Store, cron_jobs::task_label, format_time, sessions::follow_routine_label};
use crate::{
    account::user::UserKey,
    protocol::Cron,
    routines::places::{PlaceRepeat, PlaceTrigger},
};
use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use sqlx::Row;
use std::time::Duration;
use strum::{AsRefStr, EnumString};
use uuid::Uuid;

/// Where a routine's name came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, AsRefStr, EnumString)]
#[strum(serialize_all = "snake_case")]
pub(crate) enum LabelSource {
    /// The user typed it, or the assistant chose it: never replaced.
    Typed,
    /// A stand-in cut from the task until a model names the routine.
    Pending,
    /// A model named it from its task.
    Generated,
}

/// A routine waiting for a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnnamedRoutine {
    pub user: String,
    pub id: String,
    pub prompt: String,
    /// The chat its runs go to, which its naming is counted for.
    pub chat: Option<Uuid>,
}

/// What a generated name is for: the task it was made from must still be the routine's.
pub(crate) struct RoutineName<'a> {
    pub user: &'a str,
    pub id: &'a str,
    pub prompt: &'a str,
}

/// Whether `text` is 1 to `max` characters long.
fn within(text: &str, max: usize) -> bool {
    !text.is_empty() && text.chars().count() <= max
}

fn check_label(label: &str) -> Result<()> {
    if !within(label, 200) {
        bail!("cron label must be 1-200 characters");
    }

    Ok(())
}

fn check_prompt(prompt: &str) -> Result<()> {
    if !within(prompt, 4000) {
        bail!("cron prompt must be 1-4000 characters");
    }

    Ok(())
}

fn check_schedule(schedule: &str) -> Result<()> {
    if !within(schedule, 100) {
        bail!("cron schedule must be 1-100 characters");
    }

    Ok(())
}

/// Whether a place schedule runs only once; `None` for other schedules.
fn place_once(schedule: &str) -> Option<bool> {
    (schedule)
        .parse::<PlaceTrigger>()
        .ok()
        .map(|trigger| trigger.repeat == PlaceRepeat::Once)
}

impl Store {
    pub(crate) async fn list_crons(&self, user: &UserKey) -> Result<Vec<Cron>> {
        let rows = sqlx::query(
            "SELECT id, label, prompt, schedule, enabled, created_at, run_once, last_run_at
             FROM crons WHERE user_id=$1 AND group_id IS NULL ORDER BY created_at DESC LIMIT 100",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(Cron {
                    id: r.try_get(0)?,
                    label: r.try_get(1)?,
                    prompt: r.try_get(2)?,
                    schedule: r.try_get(3)?,
                    enabled: r.try_get(4)?,
                    created_at: format_time(r.try_get(5)?),
                    run_once: r.try_get(6)?,
                    last_run_at: r.try_get::<Option<DateTime<Utc>>, _>(7)?.map(format_time),
                    next_run_at: None,
                })
            })
            .collect()
    }

    pub(crate) async fn create_cron(
        &self,
        user: &UserKey,
        label: &str,
        schedule: &str,
        prompt: &str,
    ) -> Result<String> {
        // Stored trimmed, so the generated place_id sees a place trigger.
        let schedule = schedule.trim();
        check_prompt(prompt)?;
        // No name, or the start of the task as the apps fill one in, is named by a model later.
        let label = label.trim();
        let cut: String = prompt.chars().take(40).collect();
        let (label, source) = if label.is_empty() {
            (task_label(prompt), LabelSource::Pending)
        } else if label == task_label(prompt) || label == cut.trim() {
            (label.to_owned(), LabelSource::Pending)
        } else {
            (label.to_owned(), LabelSource::Typed)
        };
        check_label(&label)?;
        check_schedule(schedule)?;
        self.check_place_schedule(user, schedule).await?;
        let id = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO crons (user_id, id, label, prompt, schedule, run_once, label_source)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(user.as_ref())
        .bind(&id)
        .bind(&label)
        .bind(prompt)
        .bind(schedule)
        .bind(place_once(schedule).unwrap_or(false))
        .bind(source.as_ref())
        .execute(&self.pool)
        .await?;
        self.notify_crons_changed();
        Ok(id)
    }

    pub(crate) async fn update_cron(
        &self,
        user: &UserKey,
        id: &str,
        enabled: Option<bool>,
        label: Option<&str>,
        schedule: Option<&str>,
    ) -> Result<bool> {
        if let Some(label) = label {
            check_label(label)?;
        }

        let schedule = schedule.map(str::trim);

        if let Some(schedule) = schedule {
            check_schedule(schedule)?;
            self.check_place_schedule(user, schedule).await?;
        }

        let mut tx = self.pool.begin().await?;
        let changed = sqlx::query(
            "UPDATE crons SET enabled=COALESCE($1, enabled), label=COALESCE($2, label),
                 label_source=CASE WHEN $2 IS NOT NULL THEN 'typed' ELSE label_source END,
                 schedule=COALESCE($3, schedule),
                 run_once=CASE WHEN $6 IS NOT NULL THEN $6
                     WHEN $3 IS NOT NULL AND place_id IS NOT NULL THEN FALSE
                     ELSE run_once END
             WHERE user_id=$4 AND id=$5 AND group_id IS NULL AND ($1 IS NOT NULL OR $2 IS NOT NULL OR $3 IS NOT NULL)",
        )
        .bind(enabled)
        .bind(label)
        .bind(schedule)
        .bind(user.as_ref())
        .bind(id)
        .bind(schedule.and_then(place_once))
        .execute(&mut *tx)
        .await?
        .rows_affected();
        // Chats named after the routine follow a new label.
        let bumped = if changed > 0 && label.is_some() {
            follow_routine_label(&mut tx, user.as_ref(), id).await?
        } else {
            Vec::new()
        };
        tx.commit().await?;
        self.announce(&bumped);
        self.notify_crons_changed();
        Ok(changed > 0)
    }

    /// Routines waiting for a name that were not tried in the last `wait`, oldest first.
    pub(crate) async fn routines_to_name(&self, wait: Duration) -> Result<Vec<UnnamedRoutine>> {
        let rows = sqlx::query(
            "SELECT user_id, id, prompt, chat_id FROM crons
             WHERE label_source = 'pending' AND group_id IS NULL AND btrim(prompt) <> ''
               AND (label_tried_at IS NULL OR label_tried_at < now() - $1 * interval '1 second')
             ORDER BY created_at LIMIT 20",
        )
        .bind(wait.as_secs_f64())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(UnnamedRoutine {
                    user: r.try_get(0)?,
                    id: r.try_get(1)?,
                    prompt: r.try_get(2)?,
                    chat: r.try_get(3)?,
                })
            })
            .collect()
    }

    /// Names a routine from its task, unless the user named it or the task changed since.
    /// Chats named after it follow. Returns whether it took the name.
    pub(crate) async fn set_generated_routine_label(
        &self,
        routine: RoutineName<'_>,
        label: &str,
    ) -> Result<bool> {
        check_label(label)?;
        let mut tx = self.pool.begin().await?;
        let changed = sqlx::query(
            "UPDATE crons SET label=$1, label_source='generated', label_tried_at=now()
             WHERE user_id=$2 AND id=$3 AND prompt=$4 AND label_source <> 'typed'",
        )
        .bind(label)
        .bind(routine.user)
        .bind(routine.id)
        .bind(routine.prompt)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let bumped = if changed > 0 {
            follow_routine_label(&mut tx, routine.user, routine.id).await?
        } else {
            Vec::new()
        };
        tx.commit().await?;
        self.announce(&bumped);

        if changed > 0 {
            self.notify_crons_changed();
        }

        Ok(changed > 0)
    }

    /// After a failed naming, names a routine after the start of its task until a later try.
    pub(crate) async fn routine_label_failed(&self, routine: RoutineName<'_>) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let changed = sqlx::query(
            "UPDATE crons SET label=$1, label_tried_at=now()
             WHERE user_id=$2 AND id=$3 AND prompt=$4 AND label_source = 'pending'",
        )
        .bind(task_label(routine.prompt))
        .bind(routine.user)
        .bind(routine.id)
        .bind(routine.prompt)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let bumped = if changed > 0 {
            follow_routine_label(&mut tx, routine.user, routine.id).await?
        } else {
            Vec::new()
        };
        tx.commit().await?;
        self.announce(&bumped);

        if changed > 0 {
            self.notify_crons_changed();
        }

        Ok(())
    }

    pub(crate) async fn toggle_cron(&self, user: &UserKey, id: &str) -> Result<Option<bool>> {
        let new_enabled = sqlx::query_scalar(
            "UPDATE crons SET enabled = NOT enabled WHERE user_id=$1 AND id=$2 AND group_id IS NULL RETURNING enabled",
        )
        .bind(user.as_ref())
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        self.notify_crons_changed();
        Ok(new_enabled)
    }

    pub(crate) async fn delete_cron(&self, user: &UserKey, id: &str) -> Result<bool> {
        let deleted =
            sqlx::query("DELETE FROM crons WHERE user_id=$1 AND id=$2 AND group_id IS NULL")
                .bind(user.as_ref())
                .bind(id)
                .execute(&self.pool)
                .await?
                .rows_affected();
        self.notify_crons_changed();
        Ok(deleted > 0)
    }
}

#[cfg(test)]
#[path = "../tests/store_crons.rs"]
mod tests;
