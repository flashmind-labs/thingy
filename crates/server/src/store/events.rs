//! Account events, per-user topics, Composio triggers and poll cursors.

use super::{
    Store,
    cron_jobs::{COLUMNS, job_from},
};
use crate::{
    account::user::UserKey,
    routines::events::{
        AppEvent, EventApp, EventKind, MailThread, Topic, Urgency, Verdict, limit::LimitedRun,
    },
};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use flashmind::cron::CronJob;
use serde_json::Value;
use sqlx::{Row, postgres::PgRow};
use std::{collections::HashMap, str::FromStr, time::Duration};
use strum::{EnumString, IntoStaticStr};

/// Where an event is in the pipeline.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, EnumString, IntoStaticStr, strum::AsRefStr, strum::Display,
)]
#[strum(serialize_all = "snake_case")]
pub enum EventState {
    /// Stored, waiting for the next triage.
    Pending,
    /// Handed to the triage agent, which has not decided yet.
    Triaging,
    /// Heard by a listener that started its routine as often as it may; it goes into the next start.
    Waiting,
    /// Decided on by the triage agent; its decision says what became of it.
    Triaged,
    /// Handed to the agent.
    Woken,
    /// Kept by the agent for a later digest.
    Held,
    /// Handed to the agent again in a digest.
    Digested,
}

/// A stored event as the agent is told about it.
#[derive(Debug, Clone)]
pub struct EventRow {
    pub id: i64,
    pub app: EventApp,
    pub kind: EventKind,
    pub summary: String,
    pub detail: Option<String>,
    pub ids: Value,
    pub occurred: DateTime<Utc>,
    pub state: EventState,
}

impl EventRow {
    /// Whether it may start `routine`: what a listener heard is for the one routine it names.
    pub(crate) fn is_for(&self, routine: &str) -> bool {
        self.kind != EventKind::Listener || self.ids["routine_id"] == routine
    }

    /// The mail thread it is new mail in, when its app says.
    pub(crate) fn mail_thread(&self) -> Option<MailThread> {
        if self.kind != EventKind::NewMail {
            return None;
        }

        let id = self.ids["thread_id"].as_str().filter(|id| !id.is_empty())?;
        Some(MailThread {
            app: self.app,
            id: id.into(),
        })
    }
}

/// A triage decision as the log keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct TriageRow {
    pub id: i64,
    pub decided_at: DateTime<Utc>,
    pub verdict: Verdict,
    /// For an inform.
    pub urgency: Option<Urgency>,
    /// What the main agent is told, for an inform.
    pub summary: Option<String>,
    /// Why it informs or ignores, or why the run failed.
    pub reason: String,
    /// The events the summary is about.
    pub refs: Vec<i64>,
    /// Whether an inform reached the main agent.
    pub delivered: bool,
}

/// An inform waiting for the user to see it, as the apps list it.
#[derive(Debug, Clone, PartialEq)]
pub struct UpdateRow {
    pub id: i64,
    pub decided_at: DateTime<Utc>,
    pub summary: String,
    /// The app of the first event it covers; `None` when those are gone.
    pub app: Option<EventApp>,
}

/// A decision to log, before it has an id.
#[derive(Debug, Clone)]
pub struct NewTriage<'a> {
    pub verdict: Verdict,
    pub urgency: Option<Urgency>,
    pub summary: Option<&'a str>,
    pub reason: &'a str,
    pub refs: &'a [i64],
}

/// An event with the triage decision that covered it, if any yet.
#[derive(Debug, Clone)]
pub struct RecentEvent {
    pub event: EventRow,
    pub triage: Option<TriageRow>,
}

/// A Composio trigger instance made for one of a user's accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerRow {
    pub slug: String,
    pub account_id: String,
    pub trigger_id: String,
}

/// An inbound webhook delivery claimed for waking or triage, with its payload.
#[derive(Debug, Clone)]
pub(crate) struct WebhookEvent {
    pub row: EventRow,
    pub raw: Value,
}

/// A routine that starts on events of `topic`.
#[derive(Debug, Clone)]
pub(crate) struct EventRoutine {
    pub job: CronJob,
    pub topic: Topic,
}

impl Store {
    /// The user's enabled routines that start on an app event.
    pub(crate) async fn event_routines(&self, user: &UserKey) -> Result<Vec<EventRoutine>> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS}, event_topic FROM crons
             WHERE user_id=$1 AND event_topic IS NOT NULL AND enabled ORDER BY created_at"
        ))
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        let mut routines = Vec::new();

        for row in &rows {
            let topic: String = row.try_get("event_topic")?;
            // A topic a later version dropped is ignored.
            if let Ok(topic) = Topic::from_str(&topic) {
                routines.push(EventRoutine {
                    job: job_from(row)?,
                    topic,
                });
            }
        }

        Ok(routines)
    }

    /// Counts one `run` for `user` unless `max` started within `span`, an hour at most; whether it did.
    pub(crate) async fn take_limited_run(
        &self,
        user: &str,
        run: LimitedRun,
        max: usize,
        span: Duration,
    ) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        // Two at once would each see room for the last one.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("event_agent_runs:{user}"))
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "DELETE FROM event_agent_runs
             WHERE user_id=$1 AND started_at <= now() - interval '1 hour'",
        )
        .bind(user)
        .execute(&mut *tx)
        .await?;
        let taken = sqlx::query(
            "INSERT INTO event_agent_runs (user_id, kind)
             SELECT $1, $2 WHERE
                 (SELECT COUNT(*) FROM event_agent_runs WHERE user_id=$1 AND kind=$2
                    AND started_at > now() - make_interval(secs => $4)) < $3",
        )
        .bind(user)
        .bind(run.as_ref())
        .bind(i64::try_from(max)?)
        .bind(span.as_secs_f64())
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        Ok(taken > 0)
    }

    /// Uncounts `user`'s newest `run`, which did not start.
    pub(crate) async fn give_back_limited_run(&self, user: &str, run: LimitedRun) -> Result<()> {
        sqlx::query(
            "DELETE FROM event_agent_runs WHERE id = (
                 SELECT id FROM event_agent_runs WHERE user_id=$1 AND kind=$2
                 ORDER BY started_at DESC, id DESC LIMIT 1)",
        )
        .bind(user)
        .bind(run.as_ref())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Whether triage found that email `message` needs the user; `None` when it did not decide.
    pub(crate) async fn mail_verdict(
        &self,
        user: &UserKey,
        app: EventApp,
        message: &str,
    ) -> Result<Option<bool>> {
        Ok(sqlx::query_scalar(
            "SELECT t.decision = $4 AND e.id = ANY(t.refs)
             FROM app_events e JOIN event_triage t ON t.id = e.triage_id
             WHERE e.user_id=$1 AND e.app=$2 AND e.ids->>'message_id' = $3 AND t.decision <> $5
             ORDER BY e.id DESC LIMIT 1",
        )
        .bind(user.as_ref())
        .bind(app.as_ref())
        .bind(message)
        .bind(Verdict::Inform.as_ref())
        .bind(Verdict::Failed.as_ref())
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Stores `event` and returns its id; `None` for a duplicate.
    pub(crate) async fn insert_event(
        &self,
        user: &UserKey,
        event: &AppEvent,
    ) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "INSERT INTO app_events
                 (user_id, app, kind, dedupe_key, summary, detail, ids, raw, source, occurred_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             ON CONFLICT (user_id, dedupe_key) DO NOTHING
             RETURNING id",
        )
        .bind(user.as_ref())
        .bind(event.app.as_ref())
        .bind(event.kind.as_ref())
        .bind(event.key.as_ref())
        .bind(&event.summary)
        .bind(event.detail.as_deref())
        .bind(&event.ids)
        .bind(&event.raw)
        .bind(event.source.as_ref())
        .bind(event.occurred)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Up to `limit` events in `state` received at least `age` ago, oldest first. What listeners
    /// heard and pending webhooks are left out: [`Self::take_heard_events`] and
    /// [`Self::take_webhook_events`] take them.
    pub(crate) async fn events_in(
        &self,
        user: &UserKey,
        state: EventState,
        age: Duration,
        limit: i64,
    ) -> Result<Vec<EventRow>> {
        let rows = sqlx::query(
            "SELECT id, app, kind, summary, detail, ids, occurred_at, state FROM app_events
             WHERE user_id=$1 AND state=$2 AND received_at <= now() - make_interval(secs => $3)
                 AND kind <> $5 AND NOT ($2 = $6 AND kind = $7)
             ORDER BY received_at, id LIMIT $4",
        )
        .bind(user.as_ref())
        .bind(state.as_ref())
        .bind(age.as_secs_f64())
        .bind(limit)
        .bind(EventKind::Listener.as_ref())
        .bind(EventState::Pending.as_ref())
        .bind(EventKind::Webhook.as_ref())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(event_row).collect()
    }

    /// Moves pending webhook deliveries to triaging, oldest first, with their payloads.
    pub(crate) async fn take_webhook_events(&self, user: &UserKey) -> Result<Vec<WebhookEvent>> {
        let rows = sqlx::query(
            "UPDATE app_events SET state=$2, state_at=now()
             WHERE user_id=$1 AND state=$3 AND kind=$4
             RETURNING id, app, kind, summary, detail, ids, raw, occurred_at, state",
        )
        .bind(user.as_ref())
        .bind(EventState::Triaging.as_ref())
        .bind(EventState::Pending.as_ref())
        .bind(EventKind::Webhook.as_ref())
        .fetch_all(&self.pool)
        .await?;
        let mut events: Vec<WebhookEvent> = rows
            .iter()
            .map(|row| {
                Ok(WebhookEvent {
                    row: event_row(row)?,
                    raw: row.try_get("raw")?,
                })
            })
            .collect::<Result<_>>()?;
        events.sort_by_key(|event| event.row.id);
        Ok(events)
    }

    /// Moves what the user's listeners heard from pending to triaging, for their routines.
    pub(crate) async fn take_heard_events(&self, user: &UserKey) -> Result<Vec<EventRow>> {
        let rows = sqlx::query(
            "UPDATE app_events SET state=$2, state_at=now()
             WHERE user_id=$1 AND state=$3 AND kind=$4
             RETURNING id, app, kind, summary, detail, ids, occurred_at, state",
        )
        .bind(user.as_ref())
        .bind(EventState::Triaging.as_ref())
        .bind(EventState::Pending.as_ref())
        .bind(EventKind::Listener.as_ref())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(event_row).collect()
    }

    /// Logs a triage decision and moves its triaging `events` to triaged; returns the decision id.
    pub(crate) async fn insert_triage(
        &self,
        user: &UserKey,
        triage: &NewTriage<'_>,
        events: &[i64],
    ) -> Result<i64> {
        let mut tx = self.pool.begin().await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO event_triage (user_id, decision, urgency, summary, reason, refs)
             VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
        )
        .bind(user.as_ref())
        .bind(triage.verdict.as_ref())
        .bind(triage.urgency.map(<&'static str>::from))
        .bind(triage.summary)
        .bind(triage.reason)
        .bind(triage.refs)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE app_events SET state=$4, state_at=now(), triage_id=$5
             WHERE user_id=$1 AND id = ANY($2) AND state=$3",
        )
        .bind(user.as_ref())
        .bind(events)
        .bind(EventState::Triaging.as_ref())
        .bind(EventState::Triaged.as_ref())
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Informs decided after `since` not yet handed to the main agent, oldest first.
    pub(crate) async fn undelivered_informs(
        &self,
        user: &UserKey,
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<TriageRow>> {
        let rows = sqlx::query(
            "SELECT id, decided_at, decision, urgency, summary, reason, refs, delivered_at
             FROM event_triage
             WHERE user_id=$1 AND decision=$2 AND delivered_at IS NULL AND decided_at > $3
             ORDER BY decided_at, id LIMIT $4",
        )
        .bind(user.as_ref())
        .bind(Verdict::Inform.as_ref())
        .bind(since)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(triage_row).collect()
    }

    /// Undelivered informs decided after `since`, newest first, with their app.
    pub(crate) async fn waiting_updates(
        &self,
        user: &UserKey,
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<UpdateRow>> {
        let rows = sqlx::query(
            "SELECT t.id, t.decided_at, COALESCE(t.summary, '') AS summary,
                    (SELECT e.app FROM app_events e
                     WHERE e.user_id=t.user_id AND e.id = ANY(t.refs)
                     ORDER BY e.id LIMIT 1) AS app
             FROM event_triage t
             WHERE t.user_id=$1 AND t.decision=$2 AND t.delivered_at IS NULL
                 AND t.decided_at > $3
             ORDER BY t.decided_at DESC, t.id DESC LIMIT $4",
        )
        .bind(user.as_ref())
        .bind(Verdict::Inform.as_ref())
        .bind(since)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(update_row).collect()
    }

    /// Marks informs as handed to the main agent, in run `run_id` if a wake.
    pub(crate) async fn mark_delivered(
        &self,
        user: &UserKey,
        ids: &[i64],
        run_id: Option<&str>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE event_triage SET delivered_at=now(), run_id=$3
             WHERE user_id=$1 AND id = ANY($2) AND delivered_at IS NULL",
        )
        .bind(user.as_ref())
        .bind(ids)
        .bind(run_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Requeues events left in triage when the server stopped, for every user.
    pub(crate) async fn requeue_triaging(&self) -> Result<u64> {
        Ok(sqlx::query("UPDATE app_events SET state=$2 WHERE state=$1")
            .bind(EventState::Triaging.as_ref())
            .bind(EventState::Pending.as_ref())
            .execute(&self.pool)
            .await?
            .rows_affected())
    }

    /// Requeues `user`'s events stuck in triage longer than `after` (their run died).
    pub(crate) async fn requeue_stale_triaging(
        &self,
        user: &UserKey,
        after: Duration,
    ) -> Result<u64> {
        Ok(sqlx::query(
            "UPDATE app_events SET state=$3, state_at=now()
             WHERE user_id=$1 AND state=$2 AND state_at < now() - $4 * interval '1 second'",
        )
        .bind(user.as_ref())
        .bind(EventState::Triaging.as_ref())
        .bind(EventState::Pending.as_ref())
        .bind(after.as_secs_f64())
        .execute(&self.pool)
        .await?
        .rows_affected())
    }

    /// Events received since `since`, newest first, with their covering triage decision.
    pub(crate) async fn recent_events(
        &self,
        user: &UserKey,
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<RecentEvent>> {
        let rows = sqlx::query(
            "SELECT e.id, e.app, e.kind, e.summary, e.detail, e.ids, e.occurred_at, e.state,
                    t.id AS t_id, t.decided_at, t.decision, t.urgency, t.summary AS t_summary,
                    t.reason, t.refs, t.delivered_at
             FROM app_events e LEFT JOIN event_triage t ON t.id = e.triage_id
             WHERE e.user_id=$1 AND e.received_at >= $2
             ORDER BY e.received_at DESC, e.id DESC LIMIT $3",
        )
        .bind(user.as_ref())
        .bind(since)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let triage_id: Option<i64> = row.try_get("t_id")?;
                let triage = match triage_id {
                    Some(id) => Some(triage_fields(row, id, "t_summary")?),
                    None => None,
                };
                Ok(RecentEvent {
                    event: event_row(row)?,
                    triage,
                })
            })
            .collect()
    }

    /// Moves those of `ids` still in `from` to `to`, and returns how many moved.
    pub(crate) async fn move_events(
        &self,
        user: &UserKey,
        ids: &[i64],
        from: EventState,
        to: EventState,
        run_id: Option<&str>,
    ) -> Result<u64> {
        Ok(sqlx::query(
            "UPDATE app_events SET state=$4, state_at=now(), run_id=COALESCE($5, run_id)
             WHERE user_id=$1 AND id = ANY($2) AND state=$3",
        )
        .bind(user.as_ref())
        .bind(ids)
        .bind(from.as_ref())
        .bind(to.as_ref())
        .bind(run_id)
        .execute(&self.pool)
        .await?
        .rows_affected())
    }

    /// Forgets events received and triage decisions made before `before`.
    pub(crate) async fn prune_events(&self, user: &UserKey, before: DateTime<Utc>) -> Result<u64> {
        sqlx::query("DELETE FROM event_triage WHERE user_id=$1 AND decided_at < $2")
            .bind(user.as_ref())
            .bind(before)
            .execute(&self.pool)
            .await?;
        Ok(
            sqlx::query("DELETE FROM app_events WHERE user_id=$1 AND received_at < $2")
                .bind(user.as_ref())
                .bind(before)
                .execute(&self.pool)
                .await?
                .rows_affected(),
        )
    }

    /// The topics the user chose, on or off. Others keep their default.
    pub(crate) async fn event_topics(&self, user: &UserKey) -> Result<HashMap<Topic, bool>> {
        let rows = sqlx::query("SELECT topic, enabled FROM event_topics WHERE user_id=$1")
            .bind(user.as_ref())
            .fetch_all(&self.pool)
            .await?;
        let mut topics = HashMap::new();

        for row in rows {
            let topic: String = row.try_get("topic")?;
            // A topic a later version dropped is ignored.
            if let Ok(topic) = Topic::from_str(&topic) {
                topics.insert(topic, row.try_get("enabled")?);
            }
        }

        Ok(topics)
    }

    pub(crate) async fn set_event_topic(
        &self,
        user: &UserKey,
        topic: Topic,
        enabled: bool,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO event_topics (user_id, topic, enabled) VALUES ($1, $2, $3)
             ON CONFLICT (user_id, topic) DO UPDATE SET enabled=excluded.enabled",
        )
        .bind(user.as_ref())
        .bind(topic.as_ref())
        .bind(enabled)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn save_event_trigger(&self, user: &UserKey, row: &TriggerRow) -> Result<()> {
        sqlx::query(
            "INSERT INTO event_triggers (user_id, slug, account_id, trigger_id)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (user_id, slug, account_id) DO UPDATE SET trigger_id=excluded.trigger_id",
        )
        .bind(user.as_ref())
        .bind(&row.slug)
        .bind(&row.account_id)
        .bind(&row.trigger_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn event_triggers(&self, user: &UserKey) -> Result<Vec<TriggerRow>> {
        let rows = sqlx::query(
            "SELECT slug, account_id, trigger_id FROM event_triggers WHERE user_id=$1
             ORDER BY slug, account_id",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                Ok(TriggerRow {
                    slug: row.try_get("slug")?,
                    account_id: row.try_get("account_id")?,
                    trigger_id: row.try_get("trigger_id")?,
                })
            })
            .collect()
    }

    pub(crate) async fn delete_event_trigger(
        &self,
        user: &UserKey,
        row: &TriggerRow,
    ) -> Result<()> {
        sqlx::query("DELETE FROM event_triggers WHERE user_id=$1 AND slug=$2 AND account_id=$3")
            .bind(user.as_ref())
            .bind(&row.slug)
            .bind(&row.account_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Where the poll of `source` last stopped.
    pub(crate) async fn polled_at(
        &self,
        user: &UserKey,
        source: &str,
    ) -> Result<Option<DateTime<Utc>>> {
        Ok(
            sqlx::query_scalar("SELECT polled_at FROM event_polls WHERE user_id=$1 AND source=$2")
                .bind(user.as_ref())
                .bind(source)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub(crate) async fn mark_polled(
        &self,
        user: &UserKey,
        source: &str,
        at: DateTime<Utc>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO event_polls (user_id, source, polled_at) VALUES ($1, $2, $3)
             ON CONFLICT (user_id, source) DO UPDATE SET polled_at=excluded.polled_at",
        )
        .bind(user.as_ref())
        .bind(source)
        .bind(at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

pub(super) fn event_row(row: &PgRow) -> Result<EventRow> {
    let app: String = row.try_get("app")?;
    let kind: String = row.try_get("kind")?;
    let state: String = row.try_get("state")?;
    Ok(EventRow {
        id: row.try_get("id")?,
        app: EventApp::from_str(&app).with_context(|| format!("event app {app}"))?,
        kind: EventKind::from_str(&kind).with_context(|| format!("event kind {kind}"))?,
        summary: row.try_get("summary")?,
        detail: row.try_get("detail")?,
        ids: row.try_get("ids")?,
        occurred: row.try_get("occurred_at")?,
        state: EventState::from_str(&state).with_context(|| format!("event state {state}"))?,
    })
}

fn update_row(row: &PgRow) -> Result<UpdateRow> {
    let app: Option<String> = row.try_get("app")?;
    Ok(UpdateRow {
        id: row.try_get("id")?,
        decided_at: row.try_get("decided_at")?,
        summary: row.try_get("summary")?,
        app: app
            .map(|app| EventApp::from_str(&app).with_context(|| format!("event app {app}")))
            .transpose()?,
    })
}

pub(super) fn triage_row(row: &PgRow) -> Result<TriageRow> {
    triage_fields(row, row.try_get("id")?, "summary")
}

/// A triage decision from `row`, whose summary column is `summary`.
fn triage_fields(row: &PgRow, id: i64, summary: &str) -> Result<TriageRow> {
    let verdict: String = row.try_get("decision")?;
    let urgency: Option<String> = row.try_get("urgency")?;
    let delivered: Option<DateTime<Utc>> = row.try_get("delivered_at")?;
    Ok(TriageRow {
        id,
        decided_at: row.try_get("decided_at")?,
        verdict: Verdict::from_str(&verdict).with_context(|| format!("verdict {verdict}"))?,
        urgency: urgency
            .map(|urgency| {
                Urgency::from_str(&urgency).with_context(|| format!("urgency {urgency}"))
            })
            .transpose()?,
        summary: row.try_get(summary)?,
        reason: row.try_get("reason")?,
        refs: row.try_get("refs")?,
        delivered: delivered.is_some(),
    })
}
