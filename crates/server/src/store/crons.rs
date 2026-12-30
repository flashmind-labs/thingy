//! The user's routines as the phone lists and edits them.

use super::{
    RunStatus, Store,
    chats::{SessionChat, ensure_session},
    cron_jobs::task_label,
    format_time, pg_text,
    sessions::follow_routine_label,
    updates::{Readers, UpdateOp, log_chat},
};
use crate::{
    account::user::UserKey,
    protocol::{Cron, RoutineThread},
    routines::{
        events::EventTrigger,
        places::{PlaceRepeat, PlaceTrigger},
    },
};
use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use flashmind::core::Conversation;
use sqlx::{Postgres, Row, Transaction};
use std::time::Duration;
use strum::{AsRefStr, EnumString};
use uuid::Uuid;

pub(crate) struct RoutineUpdate<'a> {
    pub enabled: Option<bool>,
    pub label: Option<&'a str>,
    pub schedule: Option<&'a str>,
    pub bot: Option<Option<&'a str>>,
    pub thread: Option<RoutineThread>,
}

/// How many recorded runs are kept per routine for inspection.
const MAX_CRON_RUNS: i64 = 20;

/// One recorded run of a routine, kept even when the run stayed quiet or failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CronRun {
    pub id: String,
    pub cron_id: String,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub status: String,
    pub notified: bool,
    pub note: String,
    /// `note` can repeat a chat that another person shared.
    pub read_shared: bool,
}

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

    if EventTrigger::claims(schedule) && schedule.parse::<EventTrigger>().is_err() {
        bail!("an event schedule is event:<topic>, with a topic event_topics lists");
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
            "SELECT id, label, prompt, schedule, enabled, created_at, run_once, last_run_at, chat_id, bot_id, fresh_thread
             FROM crons WHERE user_id=$1 AND group_id IS NULL ORDER BY created_at DESC",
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
                    chat_id: r.try_get::<Option<Uuid>, _>(8)?.map(|id| id.to_string()),
                    bot_id: r.try_get(9)?,
                    fresh_thread: r.try_get(10)?,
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
        self.insert_cron(user, label, schedule, prompt, None, (Uuid::new_v4(), false))
            .await
    }

    /// A routine whose runs reply in `chat`, which it was asked for in.
    pub(crate) async fn create_cron_in_chat(
        &self,
        user: &UserKey,
        label: &str,
        schedule: &str,
        prompt: &str,
        chat: Uuid,
    ) -> Result<String> {
        self.insert_cron(user, label, schedule, prompt, None, (chat, false))
            .await
    }

    pub(crate) async fn create_cron_for_bot(
        &self,
        user: &UserKey,
        label: &str,
        schedule: &str,
        prompt: &str,
        bot_id: Option<&str>,
        thread: Option<crate::protocol::RoutineThread>,
    ) -> Result<String> {
        let destination = self.routine_destination(user, bot_id, thread).await?;
        self.insert_cron(user, label, schedule, prompt, bot_id, destination)
            .await
    }

    async fn routine_destination(
        &self,
        user: &UserKey,
        bot: Option<&str>,
        thread: Option<RoutineThread>,
    ) -> Result<(Uuid, bool)> {
        match (bot, thread) {
            (_, None) => Ok((Uuid::new_v4(), false)),
            (None, _) => bail!("Choose a bot for this thread."),
            (Some(_), Some(RoutineThread::Fresh)) => Ok((Uuid::new_v4(), true)),
            (Some(id), Some(RoutineThread::Existing { chat })) => {
                if self
                    .chat_bot(user, chat)
                    .await?
                    .is_none_or(|owner| owner.id != id)
                {
                    bail!("Choose an existing chat belonging to this bot.");
                }

                Ok((chat, false))
            }
        }
    }

    async fn insert_cron(
        &self,
        user: &UserKey,
        label: &str,
        schedule: &str,
        prompt: &str,
        bot_id: Option<&str>,
        (chat_id, fresh_thread): (Uuid, bool),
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

        let bot_id = self.checked_bot(user, bot_id).await?;

        let id = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO crons (user_id, id, label, prompt, schedule, run_once, chat_id, label_source, bot_id, fresh_thread)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(user.as_ref())
        .bind(&id)
        .bind(&label)
        .bind(prompt)
        .bind(schedule)
        .bind(place_once(schedule).unwrap_or(false))
        .bind(chat_id)
        .bind(source.as_ref())
        .bind(bot_id)
        .bind(fresh_thread)
        .execute(&self.pool)
        .await?;
        self.notify_crons_changed();
        Ok(id)
    }

    /// The user's bot `id` names, trimmed; `None` for an empty one.
    async fn checked_bot<'a>(
        &self,
        user: &UserKey,
        id: Option<&'a str>,
    ) -> Result<Option<&'a str>> {
        let id = id.map(str::trim).filter(|id| !id.is_empty());

        if let Some(id) = id
            && self.get_bot(user, id).await?.is_none()
        {
            bail!("bot not found");
        }

        Ok(id)
    }

    pub(crate) async fn update_cron_with_bot(
        &self,
        user: &UserKey,
        id: &str,
        update: RoutineUpdate<'_>,
    ) -> Result<bool> {
        let RoutineUpdate {
            enabled,
            label,
            schedule,
            bot,
            thread,
        } = update;

        if let Some(label) = label {
            check_label(label)?;
        }

        let schedule = schedule.map(str::trim);

        if let Some(schedule) = schedule {
            check_schedule(schedule)?;
            self.check_place_schedule(user, schedule).await?;
        }

        let set_bot = bot.is_some();
        let bot_value = self.checked_bot(user, bot.flatten()).await?;

        // A different bot must never inherit the old thread's conversation.
        let destination = if set_bot || thread.is_some() {
            Some(self.routine_destination(user, bot_value, thread).await?)
        } else {
            None
        };
        let mut tx = self.pool.begin().await?;
        let changed = sqlx::query(
            "UPDATE crons SET enabled=COALESCE($1, enabled), label=COALESCE($2, label),
                 label_source=CASE WHEN $2 IS NOT NULL THEN 'typed' ELSE label_source END,
                 schedule=COALESCE($3, schedule),
                 run_once=CASE WHEN $6 IS NOT NULL THEN $6
                     WHEN $3 IS NOT NULL AND place_id IS NOT NULL THEN FALSE
                     ELSE run_once END,
                 armed_at=CASE WHEN (NOT enabled AND COALESCE($1, enabled))
                     OR ($3 IS NOT NULL AND schedule IS DISTINCT FROM $3)
                     THEN now() ELSE armed_at END,
                 bot_id=CASE WHEN $7 THEN $8 ELSE bot_id END,
                 chat_id=COALESCE($9, chat_id), fresh_thread=COALESCE($10, fresh_thread)
             WHERE user_id=$4 AND id=$5 AND group_id IS NULL
               AND ($1 IS NOT NULL OR $2 IS NOT NULL OR $3 IS NOT NULL OR $7)",
        )
        .bind(enabled)
        .bind(label)
        .bind(schedule)
        .bind(user.as_ref())
        .bind(id)
        .bind(schedule.and_then(place_once))
        .bind(set_bot)
        .bind(bot_value)
        .bind(destination.map(|(chat, _)| chat))
        .bind(destination.map(|(_, fresh)| fresh))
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

    /// Routines waiting for a name, oldest first. A failed one waits `wait`, doubling with each failure.
    pub(crate) async fn routines_to_name(&self, wait: Duration) -> Result<Vec<UnnamedRoutine>> {
        let rows = sqlx::query(
            "SELECT user_id, id, prompt, chat_id FROM crons
             WHERE label_source = 'pending' AND group_id IS NULL AND btrim(prompt) <> ''
               AND (label_tried_at IS NULL OR label_tried_at < now() - $1
                    * power(2, LEAST(GREATEST(label_tries - 1, 0), 10)) * interval '1 second')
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
            "UPDATE crons SET label=$1, label_source='generated', label_tried_at=now(), label_tries=0
             WHERE user_id=$2 AND id=$3 AND prompt=$4 AND label_source <> 'typed'",
        )
        .bind(label)
        .bind(routine.user)
        .bind(routine.id)
        .bind(routine.prompt)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        self.finish_label(tx, routine, changed > 0).await?;
        Ok(changed > 0)
    }

    /// Ends the naming of `routine`: its chats follow the label when it `changed`.
    async fn finish_label(
        &self,
        mut tx: Transaction<'_, Postgres>,
        routine: RoutineName<'_>,
        changed: bool,
    ) -> Result<()> {
        let bumped = if changed {
            follow_routine_label(&mut tx, routine.user, routine.id).await?
        } else {
            Vec::new()
        };
        tx.commit().await?;
        self.announce(&bumped);

        if changed {
            self.notify_crons_changed();
        }

        Ok(())
    }

    /// After a failed naming, names a routine after the start of its task until a later try.
    pub(crate) async fn routine_label_failed(&self, routine: RoutineName<'_>) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let changed = sqlx::query(
            "UPDATE crons SET label=$1, label_tried_at=now(), label_tries=label_tries+1
             WHERE user_id=$2 AND id=$3 AND prompt=$4 AND label_source = 'pending'",
        )
        .bind(task_label(routine.prompt))
        .bind(routine.user)
        .bind(routine.id)
        .bind(routine.prompt)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        self.finish_label(tx, routine, changed > 0).await
    }

    pub(crate) async fn toggle_cron(&self, user: &UserKey, id: &str) -> Result<Option<bool>> {
        let new_enabled = sqlx::query_scalar(
            "UPDATE crons
             SET enabled = NOT enabled,
                 armed_at = CASE WHEN NOT enabled THEN now() ELSE armed_at END
             WHERE user_id=$1 AND id=$2 AND group_id IS NULL
             RETURNING enabled",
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

    /// Opens routine `id`'s dedicated chat, creating the chat row if needed, and returns its id.
    /// Returns `None` when the user has no such routine.
    pub(crate) async fn open_cron_chat(&self, user: &UserKey, id: &str) -> Result<Option<Uuid>> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(
            "SELECT label, chat_id, bot_id FROM crons
             WHERE user_id=$1 AND id=$2 AND group_id IS NULL FOR UPDATE",
        )
        .bind(user.as_ref())
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            tx.rollback().await?;
            return Ok(None);
        };
        let label: String = row.try_get(0)?;
        let stored_chat: Option<Uuid> = row.try_get(1)?;
        let bot_id: Option<String> = row.try_get(2)?;
        let mut chat = stored_chat.unwrap_or_else(Uuid::new_v4);
        let mut chat_changed = stored_chat.is_none();

        let mut session = ensure_session(&mut tx, user.as_ref(), chat).await?;

        if session == SessionChat::Taken {
            chat = Uuid::new_v4();
            chat_changed = true;
            session = ensure_session(&mut tx, user.as_ref(), chat).await?;

            if session != SessionChat::New {
                bail!("a fresh chat id was already taken");
            }
        }

        if chat_changed {
            sqlx::query("UPDATE crons SET chat_id=$3 WHERE user_id=$1 AND id=$2")
                .bind(user.as_ref())
                .bind(id)
                .bind(chat)
                .execute(&mut *tx)
                .await?;
        }

        let mut bot_bound = false;

        if let Some(bot) = bot_id.as_deref() {
            bot_bound = sqlx::query(
                "UPDATE chats SET bot_id = $2 WHERE id = $1 AND kind = 'session' AND bot_id IS DISTINCT FROM $2",
            )
            .bind(chat)
            .bind(bot)
            .execute(&mut *tx)
            .await?
            .rows_affected()
                > 0;
        }

        sqlx::query(
            "INSERT INTO sessions (chat_id, context) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(chat)
        .bind(serde_json::to_string(&Conversation::new())?)
        .execute(&mut *tx)
        .await?;

        let titled = if !label.is_empty() {
            sqlx::query(
                "UPDATE chats SET title = $2, title_routine = $3, titled_at = now()
                 WHERE id = $1 AND kind = 'session' AND NOT title_manual
                   AND ($4 OR title_routine IS NULL)
                   AND (title IS DISTINCT FROM $2 OR title_routine IS DISTINCT FROM $3)",
            )
            .bind(chat)
            .bind(&label)
            .bind(id)
            .bind(session == SessionChat::New)
            .execute(&mut *tx)
            .await?
            .rows_affected()
                > 0
        } else {
            false
        };

        let bumped = if session == SessionChat::New || titled || bot_bound {
            log_chat(&mut tx, chat, UpdateOp::Chat, Readers::User(user.as_ref())).await?
        } else {
            Vec::new()
        };

        tx.commit().await?;
        self.announce(&bumped);

        if chat_changed {
            self.notify_crons_changed();
        }

        Ok(Some(chat))
    }

    /// Records that a routine run started, pruning older rows beyond `MAX_CRON_RUNS`.
    /// Silently does nothing when the routine was deleted before the run began.
    pub(crate) async fn record_cron_run_start(
        &self,
        user: &UserKey,
        cron_id: &str,
        run_id: &str,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let inserted = sqlx::query(
            "INSERT INTO cron_runs (id, user_id, cron_id, status)
             SELECT $1, user_id, id, 'running'
             FROM crons
             WHERE user_id = $2 AND id = $3
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(run_id)
        .bind(user.as_ref())
        .bind(cron_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if inserted > 0 {
            sqlx::query("UPDATE crons c SET chat_id = r.chat_id FROM runs r
                WHERE c.id = $1 AND c.user_id = $2 AND c.fresh_thread AND r.id = $3 AND r.user_id = c.user_id")
                .bind(cron_id).bind(user.as_ref()).bind(run_id).execute(&mut *tx).await?;

            sqlx::query(
                "DELETE FROM cron_runs
                 WHERE user_id = $1 AND cron_id = $2 AND id NOT IN (
                     SELECT id FROM cron_runs
                     WHERE user_id = $1 AND cron_id = $2
                     ORDER BY started_at DESC, id DESC
                     LIMIT $3
                 )",
            )
            .bind(user.as_ref())
            .bind(cron_id)
            .bind(MAX_CRON_RUNS)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    /// Records how a routine run ended, whether it notified the user, and a short note.
    pub(crate) async fn record_cron_run_finish(
        &self,
        run_id: &str,
        status: &str,
        notified: bool,
        note: &str,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE cron_runs
             SET finished_at = now(), status = $2, notified = $3, note = $4,
                 -- The chat and its runs can go before the routine does. One gone already counts.
                 read_shared = COALESCE((
                     SELECT r.read_shared OR c.shared_from IS NOT NULL
                     FROM runs r JOIN chats c ON c.id = r.chat_id WHERE r.id = $1
                 ), TRUE)
             WHERE id = $1",
        )
        .bind(run_id)
        .bind(status)
        .bind(notified)
        .bind(pg_text(note))
        .execute(&self.pool)
        .await?;

        // A run that broke off told nothing, so the next one must read the same source again.
        if [
            RunStatus::Failed,
            RunStatus::Interrupted,
            RunStatus::Cancelled,
        ]
        .iter()
        .any(|ended| ended.as_ref() == status)
        {
            sqlx::query(
                "UPDATE crons c SET source_seen=NULL FROM cron_runs r
                 WHERE r.id=$1 AND c.user_id=r.user_id AND c.id=r.cron_id",
            )
            .bind(run_id)
            .execute(&self.pool)
            .await?;
        }

        Ok(())
    }

    /// Up to `per_routine` most recent runs for each of `user`'s routines, newest first.
    pub(crate) async fn recent_cron_runs(
        &self,
        user: &UserKey,
        per_routine: i64,
    ) -> Result<Vec<CronRun>> {
        let rows = sqlx::query(
            "SELECT id, cron_id, started_at, finished_at, status, notified, note, read_shared
             FROM (
                 SELECT id, cron_id, started_at, finished_at, status, notified, note, read_shared,
                        row_number() OVER (
                            PARTITION BY cron_id ORDER BY started_at DESC, id DESC
                        ) AS rn
                 FROM cron_runs
                 WHERE user_id = $1
             ) ranked
             WHERE rn <= $2
             ORDER BY cron_id, started_at DESC, id DESC",
        )
        .bind(user.as_ref())
        .bind(per_routine)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(CronRun {
                    id: r.try_get(0)?,
                    cron_id: r.try_get(1)?,
                    started_at: r.try_get(2)?,
                    finished_at: r.try_get(3)?,
                    status: r.try_get(4)?,
                    notified: r.try_get(5)?,
                    note: r.try_get(6)?,
                    read_shared: r.try_get(7)?,
                })
            })
            .collect()
    }
}
