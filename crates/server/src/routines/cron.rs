use std::{collections::HashMap, path::Path, sync::Arc};

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, TimeDelta, Utc};
use chrono_tz::{Tz, UTC};
use flashmind::{
    core::CancellationToken,
    cron::{
        CronCreateTool, CronDeleteTool, CronEditTool, CronHandler, CronJob, CronLog, CronRegistry,
        CronRunner, CronSchedule, CronStore, JobSchedule, ScheduleOnceTool, TimezoneResolver,
    },
    types::{
        ToolRegistry,
        tool::{Tool, ToolContext, ToolResult},
    },
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    account::user::User,
    app::{App, Draws, Message},
    protocol::{DeviceKind, Run},
    routines::{digest, source_check},
    store::{ArmedCronJob, CreateRun, RoutineTitle, SessionRef, Store, decode_schedule},
};

/// Cron jobs kept in the `crons` table, all of them or one user's.
pub struct ThingyCronStore {
    store: Store,
    user: Option<String>,
}

impl ThingyCronStore {
    pub fn for_user(store: Store, user: &str) -> Self {
        Self {
            store,
            user: Some(user.to_owned()),
        }
    }
}

#[async_trait]
impl CronStore for ThingyCronStore {
    async fn list(&self) -> Result<Vec<CronJob>> {
        self.store.cron_jobs(self.user.as_deref()).await
    }

    async fn get(&self, id: Uuid) -> Result<Option<CronJob>> {
        self.store.cron_job(id, self.user.as_deref()).await
    }

    async fn upsert(&self, job: &CronJob) -> Result<()> {
        self.store.upsert_cron_job(job).await?;
        self.store.notify_crons_changed();
        Ok(())
    }

    async fn delete(&self, id: Uuid) -> Result<bool> {
        let deleted = self.store.delete_cron_job(id, self.user.as_deref()).await?;
        self.store.notify_crons_changed();
        Ok(deleted)
    }
}

/// The scheduler's view of `crons`. It only writes `last_run`, so a deleted or edited routine is not brought back.
struct SchedulerStore {
    store: Store,
}

#[async_trait]
impl CronStore for SchedulerStore {
    async fn list(&self) -> Result<Vec<CronJob>> {
        self.store.cron_jobs(None).await
    }

    async fn get(&self, id: Uuid) -> Result<Option<CronJob>> {
        self.store.cron_job(id, None).await
    }

    async fn upsert(&self, job: &CronJob) -> Result<()> {
        if !self.store.record_cron_run(job.id, job.last_run).await? {
            log::debug!(
                "cron job gone before its run was recorded; job_id={}",
                job.id
            );
        }

        Ok(())
    }

    async fn delete(&self, id: Uuid) -> Result<bool> {
        let deleted = self.store.delete_cron_job(id, None).await?;
        self.store.notify_crons_changed();
        Ok(deleted)
    }
}

/// The tool a routine's run ends its own routine with.
pub(crate) const END_ROUTINE: &str = "end_routine";

/// Starts the context line that marks a routine's turn.
const SCHEDULED_TASK: &str = "Scheduled task";

/// How the model answers a routine, sent only on routine turns.
const SCHEDULED_RULE: &str = "The message is the note you wrote yourself when you set up \
this task, not something the user said, and nobody is watching this chat. \
To tell the user something, call notify_user, then write it to them in one or two short, \
specific sentences of plain text, without Markdown; it is sent as the notification and \
added to this chat as your message. A reminder is always sent. A check is sent only when \
the note's condition is met, judged against what the note says is already known; \
otherwise do not call notify_user and end with one line on what you found, which the user \
never sees. A check that waits for one thing, such as a reply, a delivery or a launch, is \
done once you have told the user it happened, or once its note's end condition is met: \
then also call end_routine, so it stops and the user hears the news once. \
A watch on one outcome whose note names no end, such as an application, an order, a case \
or a request, ends at its final outcome (approved, rejected, delivered, closed or \
cancelled), not at a step on the way such as a request for documents: tell the user, then \
call end_routine. A routine meant to repeat, such as a daily digest or a weekly check, \
keeps running: never end it. Do not mention that a task ran or that this is a reminder. \
When the task needs the user's Mac and it is not connected, do the rest, then call \
wait_for_user if you have it: what is left runs by itself later, so never ask the user to \
open Thingy or to ask you to resume. \
You cannot set up or change reminders or routines here; end_routine ends only this one.";

/// What a routine's run sees besides its note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sees {
    /// The chat it lives in, with its own earlier runs.
    Chat,
    /// Nothing: the note holds outside text.
    NoteOnly,
}

impl Sees {
    /// How the model is told.
    fn rule(self) -> &'static str {
        match self {
            Sees::Chat => {
                "The earlier messages are background: the conversation this task belongs to and \
                 what its earlier runs found. Do only this task. Do not answer old messages, do \
                 not take an earlier yes as leave for a new action, and do not repeat news the \
                 user already got here."
            }
            Sees::NoteOnly => {
                "You see only this note, not the chat's earlier messages. Do the task."
            }
        }
    }
}

/// Whether a routine's run tells the user whatever the model does: a digest,
/// and a job that runs once, since nothing comes after a reminder the model
/// kept to itself.
fn always_sent(job: &CronJob) -> bool {
    job.once || digest::is_digest(job)
}

/// Tools that set up, change or delete scheduled work; a routine's run gets [`EndRoutineTool`] instead.
pub const CHANGING_TOOLS: &[&str] = &[
    "cron_create",
    "cron_edit",
    "cron_delete",
    "schedule_once",
    "place_routine",
    "event_routine",
    "routine_check",
];

/// Takes [`CHANGING_TOOLS`] out of `registry`.
pub(crate) fn remove_changing_tools(registry: &mut ToolRegistry) {
    for name in CHANGING_TOOLS {
        registry.remove(name);
    }
}

/// The context lines for a routine's turn, read back by [`scheduled_label`].
pub(crate) fn scheduled_context(label: &str, sees: Sees) -> String {
    let sees = sees.rule();
    let label = label.replace('\n', " ");
    let label = label.trim();
    if label.is_empty() {
        format!("{SCHEDULED_TASK}\n{sees} {SCHEDULED_RULE}")
    } else {
        format!("{SCHEDULED_TASK}: {label}\n{sees} {SCHEDULED_RULE}")
    }
}

/// The routine's label in a [`scheduled_context`], or `None` for a turn the user started.
pub fn scheduled_label(context: &str) -> Option<&str> {
    context
        .lines()
        .find_map(|line| match line.strip_prefix(SCHEDULED_TASK)? {
            "" => Some(""),
            rest => rest.strip_prefix(": "),
        })
}

/// The label of an old routine run sent as `[Scheduled: label] task`.
pub fn legacy_scheduled_label(content: &str) -> Option<&str> {
    if content.starts_with("[Scheduled] ") {
        return Some("");
    }

    let rest = content.strip_prefix("[Scheduled: ")?;
    let (label, _) = rest.split_once("] ")?;
    Some(label)
}

/// Why a routine starts now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// Its time or its event came: it waits for its chat when that is busy.
    Due,
    /// Its time passed while the server was away.
    Missed,
    /// The user asked for a run now, so it runs even with nothing new to read.
    Asked,
}

/// Starts a run for `job`, when due or run early by the user. `None` when nothing started:
/// its chat is busy, or there was nothing new for it to read.
pub async fn run_job(
    app: &Arc<App>,
    user: &Arc<User>,
    job: &CronJob,
    start: Start,
) -> Result<Option<Run>> {
    if digest::is_digest(job) {
        return digest::run(app, user, job, start).await;
    }

    let reading = source_check::read(user, job.id).await;

    if start != Start::Asked && reading.unchanged() {
        log::info!(
            "cron run skipped, its source is unchanged; job_id={}",
            job.id
        );
        skipped(app, job).await;
        return Ok(None);
    }

    let run = submit(app, user, job, job.task.as_str().into(), start).await?;

    if run.is_some() {
        reading.started(user, job.id).await;
    }

    Ok(run)
}

/// Records that `job` came up at its time and had nothing to do, so it is not caught up later.
pub(crate) async fn skipped(app: &App, job: &CronJob) {
    if let Err(error) = app.store.record_cron_run(job.id, Some(Utc::now())).await {
        log::warn!(
            "unable to record a skipped cron run: {error:#}; job_id={}",
            job.id
        );
    }
}

/// What a routine's run is told to do.
pub(crate) struct Task<'a> {
    pub text: &'a str,
    /// Holds outside text, such as the events that started the routine, so the run only reads.
    pub outside: bool,
}

impl<'a> From<&'a str> for Task<'a> {
    fn from(text: &'a str) -> Self {
        Self {
            text,
            outside: false,
        }
    }
}

/// Whether `job` is still saved and turned on.
async fn is_on(app: &App, job: &CronJob) -> Result<bool> {
    let saved = app.store.cron_job(job.id, None).await?;
    Ok(saved.is_some_and(|job| job.enabled))
}

/// Wakes the agent with `task` as `job`'s run.
pub(crate) async fn submit(
    app: &Arc<App>,
    user: &Arc<User>,
    job: &CronJob,
    task: Task<'_>,
    start: Start,
) -> Result<Option<Run>> {
    let label = job
        .metadata
        .get("label")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let bot_id = job
        .metadata
        .get("bot_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    // Run in the chat the routine was set up from, so its reply lands
    // there. A routine made outside a chat gets a chat on its first run and
    // keeps replying in it.
    let origin = match job
        .metadata
        .get("session_id")
        .and_then(|v| v.as_str())
        .and_then(|v| v.parse::<Uuid>().ok())
    {
        Some(id) => Some(id),
        None => {
            let claimed = app.store.claim_cron_session(job.id, Uuid::new_v4()).await?;

            if claimed.is_some() {
                app.store.notify_crons_changed();
            }

            claimed
        }
    };
    let chat = origin.unwrap_or_else(Uuid::new_v4);
    let msg = || Message {
        session_id: chat,
        request_id: Uuid::new_v4(),
        message: task.text.to_owned(),
        bot_id: bot_id.clone(),
        cron_id: Some(job.id.to_string()),
        scheduled: Some(label.to_owned()),
        always_sent: always_sent(job),
        woken: None,
        images: Vec::new(),
        files: Vec::new(),
        answer: None,
        model: None,
        thinking: None,
        origin: DeviceKind::Phone {},
        platform: None,
        draws: Draws::default(),
        handed: None,
        resumed: false,
        untrusted: task.outside,
        voice: None,
        spoken: false,
        screen: None,
    };

    let mut result = app.submit(user, msg()).await;

    // The chat is busy with another run, maybe this routine's last one.
    // Waiting keeps the notice in its chat, where a run in a new chat would
    // leave it with nothing around it, and runs of one routine one at a time.
    if start == Start::Due && matches!(result, Ok(CreateRun::Conflict)) {
        log::info!("cron run waits for its chat; job_id={}", job.id);
        // A reminder that runs once is deleted before it starts, so only a
        // routine still there now can be ended or paused during the wait.
        let listed = is_on(app, job).await?;

        while matches!(result, Ok(CreateRun::Conflict))
            && !app.store.is_anothers_chat(user.id(), chat).await?
        {
            app.wait_for_run(user, chat).await?;

            if listed && !is_on(app, job).await? {
                log::info!("cron run dropped, its routine is off; job_id={}", job.id);
                return Ok(None);
            }

            result = app.submit(user, msg()).await;
        }
    }

    match result {
        Ok(CreateRun::Created(run)) => {
            if let Err(error) = user
                .record_cron_run_start(&job.id.to_string(), &run.id)
                .await
            {
                log::warn!(
                    "unable to record cron run start: {error}; job_id={}",
                    job.id
                );
            }

            // A chat about a routine is named after it, unless another routine already names it.
            let session = SessionRef {
                user: user.id().to_owned(),
                id: chat,
            };

            if let Err(error) = app
                .store
                .title_from_routine(&session, job.id, RoutineTitle::IfUnnamed)
                .await
            {
                log::warn!(
                    "unable to name a routine's chat: {error}; job_id={}",
                    job.id
                );
            }

            Ok(Some(run))
        }
        Ok(CreateRun::Restarting) => {
            log::info!(
                "cron run not created, the server is restarting; job_id={}",
                job.id
            );
            Ok(None)
        }
        Ok(_) => {
            log::info!("cron run not created, its chat is busy; job_id={}", job.id);
            Ok(None)
        }
        Err(e) => {
            log::error!("failed to submit cron run: {e}; job_id={}", job.id);
            Err(e)
        }
    }
}

/// Ends the routine whose run calls it, and no other; it takes no arguments.
pub(crate) struct EndRoutineTool {
    store: Store,
    user: String,
    routine: Uuid,
}

impl EndRoutineTool {
    pub(crate) fn new(store: Store, user: &str, routine: Uuid) -> Self {
        Self {
            store,
            user: user.to_owned(),
            routine,
        }
    }
}

#[async_trait]
impl Tool for EndRoutineTool {
    fn name(&self) -> &str {
        END_ROUTINE
    }

    fn description(&self) -> &str {
        "End the routine running now, so it never runs again. Call it once a check that \
         waits for one thing has told the user, or its note's end condition is met. It ends only this routine."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let deleted = self
            .store
            .delete_cron_job(self.routine, Some(&self.user))
            .await?;
        self.store.notify_crons_changed();
        Ok(if deleted {
            ToolResult::success(
                ctx.tool_call_id,
                "This routine is ended and will not run again.",
            )
        } else {
            ToolResult::success(ctx.tool_call_id, "This routine had already ended.")
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Ending this routine".to_owned()
    }
}

struct ThingyCronHandler {
    app: Arc<App>,
}

#[async_trait]
impl CronHandler for ThingyCronHandler {
    async fn execute(self: Arc<Self>, job: &CronJob) -> Result<Option<String>> {
        let user_id = job
            .metadata
            .get("user_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("job missing user_id in metadata"))?;
        let Some(user) = self.app.user(user_id) else {
            log::warn!("cron job for an unknown user; job_id={}", job.id);
            return Ok(None);
        };

        let run = run_job(&self.app, &user, job, Start::Due).await?;
        Ok(run.map(|run| run.id))
    }
}

struct ThingyTimezoneResolver {
    app: Arc<App>,
}

#[async_trait]
impl TimezoneResolver for ThingyTimezoneResolver {
    async fn resolve(&self, job: &CronJob) -> Option<chrono_tz::Tz> {
        let user_id = job.metadata.get("user_id")?.as_str()?;
        let tz_name = self.app.user(user_id)?.get_timezone().await.ok()?;
        tz_name.parse().ok()
    }
}

/// Minimum delay past a scheduled fire before catch-up treats it as missed,
/// so catch-up never races an on-time fire from `CronRunner`.
const MIN_CATCHUP_LAG: TimeDelta = TimeDelta::seconds(60);

/// Maximum age of a missed recurring fire that catch-up will still run.
const MAX_CATCHUP_GRACE: TimeDelta = TimeDelta::hours(6);

/// Returns the most recent missed fire of `schedule` in `tz` if one occurred
/// strictly after `since` and falls within `[MIN_CATCHUP_LAG, min(MAX_CATCHUP_GRACE, period / 2)]`.
fn missed_fire(
    schedule: &CronSchedule,
    tz: Tz,
    since: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    if since >= now {
        return None;
    }

    let window_start = now - MAX_CATCHUP_GRACE - TimeDelta::seconds(1);
    let mut cursor = since.max(window_start);
    let mut latest = None;
    let mut following = None;

    while let Some(next) = schedule.next_after_in_tz(&cursor, tz) {
        if next <= cursor {
            break;
        }

        if next <= now {
            latest = Some(next);
            cursor = next;
        } else {
            following = Some(next);
            break;
        }
    }

    let missed = latest?;
    let lag = now - missed;

    if lag < MIN_CATCHUP_LAG {
        return None;
    }

    let max_age = match following {
        Some(next) => MAX_CATCHUP_GRACE.min((next - missed) / 2),
        None => MAX_CATCHUP_GRACE,
    };

    (lag <= max_age).then_some(missed)
}

/// Starts any enabled recurring routine whose most recent scheduled fire was
/// missed within the catch-up grace window (e.g. across a restart or timezone change).
pub(crate) async fn catch_up_missed(app: &Arc<App>, now: DateTime<Utc>) -> usize {
    let jobs = match app.store.armed_recurring_cron_jobs().await {
        Ok(jobs) => jobs,
        Err(error) => {
            log::warn!("unable to load cron jobs for misfire catch-up: {error:#}");
            return 0;
        }
    };

    let mut started = 0;

    for ArmedCronJob { job, armed_at } in jobs {
        let JobSchedule::Cron(expr) = &job.schedule else {
            continue;
        };
        let Ok(schedule) = CronSchedule::parse(expr) else {
            continue;
        };
        let Some(user_id) = job.metadata.get("user_id").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(user) = app.user(user_id) else {
            continue;
        };
        let tz = user
            .get_timezone()
            .await
            .ok()
            .and_then(|name| name.parse::<Tz>().ok())
            .unwrap_or(UTC);
        let since = job
            .last_run
            .map_or(job.created_at, |last| last.max(job.created_at))
            .max(armed_at);
        let Some(missed) = missed_fire(&schedule, tz, since, now) else {
            continue;
        };

        log::info!(
            "catching up missed cron run; job_id={} missed={} tz={tz}",
            job.id,
            missed
        );

        match run_job(app, &user, &job, Start::Missed).await {
            Ok(Some(_)) => {
                started += 1;

                if let Err(error) = app.store.record_cron_run(job.id, Some(now)).await {
                    log::warn!(
                        "unable to record catch-up cron run time: {error:#}; job_id={}",
                        job.id
                    );
                }
            }
            Ok(None) => {}
            Err(error) => {
                log::warn!(
                    "unable to start catch-up cron run: {error:#}; job_id={}",
                    job.id
                );
            }
        }
    }

    started
}

pub fn start(app: Arc<App>, log_dir: &Path) -> CronRunner {
    let store = Arc::new(SchedulerStore {
        store: app.store.clone(),
    });
    let registry = Arc::new(CronRegistry::new(store));
    let handler = Arc::new(ThingyCronHandler { app: app.clone() });
    let cancel = CancellationToken::new();

    let log_path = log_dir.join("cron.log");
    let log = Arc::new(CronLog::new(log_path));

    let tz = Arc::new(ThingyTimezoneResolver { app: app.clone() });

    // The agent's tools and the API write through their own stores, whose
    // registries the runner never hears from. Pass their writes on to it,
    // and catch up any recurring routine missed across a restart or timezone change.
    let changed = app.store.crons_changed();
    let reload = registry.notify();
    let catchup_app = app.clone();
    let catchup_cancel = cancel.clone();
    tokio::spawn(async move {
        catch_up_missed(&catchup_app, Utc::now()).await;

        loop {
            tokio::select! {
                () = changed.notified() => {
                    reload.notify_one();
                    catch_up_missed(&catchup_app, Utc::now()).await;
                }
                () = catchup_cancel.cancelled() => break,
            }
        }
    });

    CronRunner::new(registry, handler, cancel)
        .with_log(log)
        .with_timezone_resolver(tz)
}

/// When `schedule` next fires, reading a cron expression in `tz_name`.
pub(crate) fn next_run(schedule: &JobSchedule, tz_name: &str) -> Option<DateTime<Utc>> {
    let expression = match schedule {
        JobSchedule::Once(at) => return Some(*at),
        JobSchedule::Cron(expression) => expression,
        JobSchedule::OnWake { .. } => return None,
    };
    let tz: Tz = tz_name.parse().unwrap_or(UTC);
    CronSchedule::parse(expression)
        .ok()?
        .next_after_in_tz(&Utc::now(), tz)
        .map(|t| t.with_timezone(&Utc))
}

/// How many recent runs `cron_list` returns for each routine.
const LIST_RECENT_RUNS: i64 = 5;

/// Lists the user's routines with schedule details, dedicated `chat_id`, and recent run history.
struct ThingyCronListTool {
    user: Arc<User>,
}

#[async_trait]
impl Tool for ThingyCronListTool {
    fn name(&self) -> &str {
        "cron_list"
    }

    fn description(&self) -> &str {
        "List the user's scheduled routines with their IDs, names, schedules, enabled state, \
         dedicated chat_id, last_run_at, next_run_at, recent_runs (status, whether the user was \
         notified, and a short note), and tasks. Use chat_read or chat_search with chat set to a \
         routine's chat_id to inspect its past messages and tool calls."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let timezone = self
            .user
            .get_timezone()
            .await
            .unwrap_or_else(|_| "UTC".to_owned());
        let crons = self.user.list_crons().await?;
        let runs = self.user.recent_cron_runs(LIST_RECENT_RUNS).await?;
        let mut by_cron: HashMap<String, Vec<_>> = HashMap::new();

        for run in runs {
            by_cron.entry(run.cron_id.clone()).or_default().push(run);
        }

        if crons.is_empty() {
            return Ok(ToolResult::success(
                ctx.tool_call_id,
                format!("Timezone: {timezone}\n\nNo scheduled routines."),
            ));
        }

        let mut sections = Vec::with_capacity(crons.len());

        for cron in crons {
            let next_run_at = next_run(&decode_schedule(cron.schedule.clone()), &timezone)
                .map(|t| t.to_rfc3339());
            let recent_runs = by_cron.remove(&cron.id).unwrap_or_default();
            let title = if cron.label.trim().is_empty() {
                cron.id.as_str()
            } else {
                cron.label.as_str()
            };
            let mut lines = vec![format!("### {title} (`{}`)", cron.id)];

            let mut meta = vec![
                format!("schedule: `{}`", cron.schedule),
                format!("enabled: {}", cron.enabled),
            ];

            if cron.run_once {
                meta.push("run_once: true".to_owned());
            }

            if let Some(chat_id) = &cron.chat_id {
                meta.push(format!("chat_id: `{chat_id}`"));
            }

            lines.push(format!("- {}", meta.join(" | ")));

            let mut timing = Vec::new();
            if let Some(last) = &cron.last_run_at {
                timing.push(format!("last_run: {last}"));
            }
            if let Some(next) = &next_run_at {
                timing.push(format!("next_run: {next}"));
            }
            if !timing.is_empty() {
                lines.push(format!("- {}", timing.join(" | ")));
            }

            lines.push(format!("- task: {}", cron.prompt));

            if !recent_runs.is_empty() {
                lines.push("- recent_runs:".to_owned());
                for run in recent_runs {
                    let mut details = vec![run.status];
                    details.push(format!("notified: {}", run.notified));
                    if let Some(finished) = run.finished_at {
                        details.push(format!("finished: {}", finished.to_rfc3339()));
                    }
                    let note = if run.note.trim().is_empty() {
                        String::new()
                    } else {
                        format!(": {}", run.note)
                    };
                    lines.push(format!(
                        "  - {} ({}){note}",
                        run.started_at.to_rfc3339(),
                        details.join(", ")
                    ));
                }
            }

            sections.push(lines.join("\n"));
        }

        Ok(ToolResult::success(
            ctx.tool_call_id,
            format!("Timezone: {timezone}\n\n{}", sections.join("\n\n")),
        ))
    }

    fn humanize(&self, _args: &Value) -> String {
        "Listing routines".to_owned()
    }
}

/// Where a newly scheduled routine's runs should post.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
enum RoutineChatTarget {
    Current,
    New,
}

/// Wraps a routine creation tool with an explicit `chat` choice (`"current"` or `"new"`)
/// and rejects unknown fields.
struct ChatRoutedCronTool {
    current: Option<Arc<dyn Tool>>,
    separate: Arc<dyn Tool>,
    description: &'static str,
    allowed_fields: Vec<String>,
}

impl ChatRoutedCronTool {
    fn new(
        current: Option<Arc<dyn Tool>>,
        separate: Arc<dyn Tool>,
        description: &'static str,
    ) -> Self {
        let mut allowed_fields: Vec<String> = separate
            .parameters()
            .get("properties")
            .and_then(Value::as_object)
            .map(|props| props.keys().cloned().collect())
            .unwrap_or_default();
        allowed_fields.push("chat".to_owned());

        Self {
            current,
            separate,
            description,
            allowed_fields,
        }
    }
}

#[async_trait]
impl Tool for ChatRoutedCronTool {
    fn name(&self) -> &str {
        self.separate.name()
    }

    fn description(&self) -> &str {
        self.description
    }

    fn parameters(&self) -> Value {
        let mut schema = self.separate.parameters();
        if let Some(obj) = schema.as_object_mut() {
            if let Some(props) = obj.get_mut("properties").and_then(Value::as_object_mut) {
                props.insert(
                    "chat".to_owned(),
                    json!({
                        "type": "string",
                        "enum": ["current", "new"],
                        "description": "Where runs post: \"current\" (default) attaches to this chat for reminders and follow-ups about what is being discussed here; \"new\" gives an unrelated standalone routine its own dedicated chat."
                    }),
                );
            }
            obj.insert("additionalProperties".to_owned(), Value::Bool(false));
        }
        schema
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let Some(mut map) = ctx.args.as_object().cloned() else {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                "Arguments must be a JSON object.",
            ));
        };

        if let Some(unknown) = map
            .keys()
            .find(|key| !self.allowed_fields.iter().any(|allowed| allowed == *key))
        {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("Unknown field: {unknown}"),
            ));
        }

        let target = match map.remove("chat") {
            None | Some(Value::Null) => RoutineChatTarget::Current,
            Some(Value::String(raw)) => match raw.parse::<RoutineChatTarget>() {
                Ok(target) => target,
                Err(_) => {
                    return Ok(ToolResult::failure(
                        ctx.tool_call_id,
                        "Invalid chat: expected \"current\" or \"new\".",
                    ));
                }
            },
            Some(_) => {
                return Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    "Invalid chat: expected \"current\" or \"new\".",
                ));
            }
        };

        let inner = match target {
            RoutineChatTarget::Current => self.current.as_ref().unwrap_or(&self.separate),
            RoutineChatTarget::New => &self.separate,
        };

        let mut inner_ctx = ctx;
        inner_ctx.args = Value::Object(map);
        inner.execute(inner_ctx).await
    }

    fn humanize(&self, args: &Value) -> String {
        self.separate.humanize(args)
    }
}

/// `cron_create`, saying that its task is a note a later run reads alone.
const CRON_CREATE: &str = "Create a repeating routine. The schedule is a POSIX 5-field cron \
     expression (minute hour day_of_month month day_of_week) in the user's time zone. By \
     default (`chat: \"current\"`) it attaches to this chat so updates appear here; pass \
     `chat: \"new\"` for an unrelated standalone routine that should have its own chat. Each \
     run starts fresh and sees only the task, so write it as a complete note to yourself: what \
     to do, what to tell the user and when to stay quiet. To wait for new mail, a calendar change \
     or GitHub activity use event_routine instead. When it watches one source in a connected app, \
     set routine_check on it, so it runs only when that source changed.";
/// `schedule_once`, likewise.
const SCHEDULE_ONCE: &str = "Schedule a one-time task, such as a reminder, at a date and time. \
     A time without an offset is the user's local time; give an offset for a time elsewhere. By \
     default (`chat: \"current\"`) it attaches to this chat; pass `chat: \"new\"` for an \
     unrelated standalone reminder that should have its own chat. The run starts fresh and sees \
     only the task, so write it as a complete note to yourself.";

pub fn register_tools(
    registry: &mut ToolRegistry,
    store: Store,
    user: Arc<User>,
    session_id: Option<&str>,
    timezone: Option<&str>,
) {
    let user_id = user.id().to_owned();
    let cron_store = Arc::new(ThingyCronStore::for_user(store, &user_id));
    let cron_registry = Arc::new(CronRegistry::new(cron_store));
    let valid_session = session_id.and_then(|id| Uuid::parse_str(id).ok());

    let create_separate: Arc<dyn Tool> = Arc::new(CronCreateTool::with_metadata(
        cron_registry.clone(),
        json!({"user_id": user_id}),
    ));
    let create_current: Option<Arc<dyn Tool>> = valid_session.map(|chat| {
        Arc::new(CronCreateTool::with_metadata(
            cron_registry.clone(),
            json!({"user_id": user_id, "session_id": chat.to_string()}),
        )) as Arc<dyn Tool>
    });

    registry.register(Arc::new(ChatRoutedCronTool::new(
        create_current,
        create_separate,
        CRON_CREATE,
    )));
    registry.register(Arc::new(ThingyCronListTool { user }));
    registry.register(Arc::new(CronEditTool::new(cron_registry.clone())));
    registry.register(Arc::new(CronDeleteTool::new(cron_registry.clone())));

    // schedule_once reads a datetime without an offset in this timezone; the
    // model writes local times like "2026-10-05T11:30:00".
    let once_separate: Arc<dyn Tool> = Arc::new(ScheduleOnceTool::with_metadata(
        cron_registry.clone(),
        json!({"user_id": user_id, "timezone": timezone}),
    ));
    let once_current: Option<Arc<dyn Tool>> = valid_session.map(|chat| {
        Arc::new(ScheduleOnceTool::with_metadata(
            cron_registry,
            json!({"user_id": user_id, "session_id": chat.to_string(), "timezone": timezone}),
        )) as Arc<dyn Tool>
    });

    registry.register(Arc::new(ChatRoutedCronTool::new(
        once_current,
        once_separate,
        SCHEDULE_ONCE,
    )));
}
