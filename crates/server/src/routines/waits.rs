//! Routine runs that wait for the user: a run that cannot finish until the user does something,
//! such as opening their Mac, saves what is left and runs again by itself once they did.

use super::{cron, digest};
use crate::{
    account::user::User,
    app::{App, Message},
    protocol::Run,
    store::{RoutineWait, RoutineWork, Store},
};
use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;
use flashmind::{
    cron::{CronJob, JobSchedule},
    types::tool::{Tool, ToolContext, ToolResult},
};
use futures::future::BoxFuture;
use iroh::endpoint::Connection;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fmt::Write,
    sync::{Arc, Mutex},
};
use strum::{AsRefStr, VariantArray};
use uuid::Uuid;

/// The tool a routine's run waits with.
pub(crate) const WAIT_FOR_USER: &str = "wait_for_user";

const MAX_LEFT_TO_DO: usize = 4000;

/// What the user does that a run waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, AsRefStr, VariantArray, Deserialize)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub(crate) enum WaitFor {
    /// Their Mac links, and lets the assistant run commands and use files.
    MacConnected,
}

/// Saves what a routine's run could not do until the user does something.
pub(crate) struct WaitForUserTool {
    pub app: Arc<App>,
    pub user: Arc<User>,
    pub run: Run,
    pub chat: Uuid,
    pub work: RoutineWork,
    /// This is not the routine's own run, but one that the answer to its card started.
    pub answered: bool,
    /// The Mac's link this run works through, if it had one when it started.
    pub mac: Option<Connection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitArgs {
    until: WaitFor,
    left_to_do: String,
}

impl WaitForUserTool {
    /// Why waiting for the Mac would not help, if so.
    fn mac_refusal(&self) -> Option<&'static str> {
        if self
            .mac
            .as_ref()
            .is_some_and(|link| link.close_reason().is_none())
        {
            return Some(
                "Not saved: the user's Mac is connected in this run. Use it now; if a call \
                 there just failed, try it once more.",
            );
        }

        let mac = self.app.mac_of(self.user.id())?;
        (!mac.access.commands).then_some(
            "Not saved: the user's Mac is connected, but they do not let Thingy run commands or \
             use files on it. Tell them in one line that this needs Run commands and use files, \
             in Thingy's Settings.",
        )
    }
}

#[async_trait]
impl Tool for WaitForUserTool {
    fn name(&self) -> &str {
        WAIT_FOR_USER
    }

    fn description(&self) -> &str {
        "Pause this task until the user does something it needs, then carry on by yourself. With \
         until mac_connected it waits for the user's Mac, when the task needs its files or \
         commands and it is not connected or went away. Do first all that does not need it, then \
         call this once, last, with what is left. A new run starts by itself as soon as the Mac \
         connects. It gets the task and your left_to_do, but not this run's steps, so write there what is done \
         already, what is left, and the ids, links and paths it needs. Never ask the user to open \
         Thingy or to ask you to resume."
    }

    fn parameters(&self) -> Value {
        let until: Vec<&str> = WaitFor::VARIANTS.iter().map(AsRef::as_ref).collect();
        json!({
            "type": "object",
            "properties": {
                "until": {"type": "string", "enum": until, "description": "What to wait for."},
                "left_to_do": {"type": "string", "minLength": 1, "maxLength": MAX_LEFT_TO_DO, "description": "What is done, what is left and what it needs, as a note to yourself"}
            },
            "required": ["until", "left_to_do"],
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let call = ctx.tool_call_id;
        let args: WaitArgs = match serde_json::from_value(ctx.args.clone()) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(call, format!("Bad arguments: {error}"))),
        };
        let left_to_do = args.left_to_do.trim();
        let length = left_to_do.chars().count();

        if !(1..=MAX_LEFT_TO_DO).contains(&length) {
            return Ok(ToolResult::failure(
                call,
                format!("left_to_do must be 1-{MAX_LEFT_TO_DO} characters, not {length}"),
            ));
        }

        let refusal = match args.until {
            WaitFor::MacConnected => self.mac_refusal(),
        };

        if let Some(refusal) = refusal {
            return Ok(ToolResult::failure(call, refusal));
        }

        let store = &self.app.store;
        let work = &self.work;
        // A routine the user turned off while its card waited stays off.
        let may_stand_alone = work.stands_alone || !self.answered;
        let read_shared = store.has_read_shared(&self.run).await?
            || self.user.shared_from(self.chat).await?.is_some();
        let wait = RoutineWait {
            id: Uuid::new_v4(),
            routine: work.routine,
            chat: self.chat,
            label: work.label.clone(),
            task: work.task.clone(),
            bot_id: work.bot_id.clone(),
            stands_alone: may_stand_alone && active(store, work.routine).await?.is_none(),
            left_to_do: left_to_do.to_owned(),
            read_shared,
            created_at: Utc::now(),
        };
        self.user.add_routine_wait(args.until, &wait).await?;

        Ok(ToolResult::success(
            call,
            "Saved. What is left runs by itself once the user's Mac connects, so do not ask them \
             to do anything and do not call end_routine. Notify them only if you have news they \
             need now; if you do, say the rest follows by itself when their Mac is on.",
        ))
    }

    fn humanize(&self, _args: &Value) -> String {
        "Waiting for your Mac".to_owned()
    }
}

/// What `run` works on, when it may leave work for later: a routine's own run, or one that
/// carries it on after its card. The last is known only from what the first saved here.
pub(crate) async fn work_of(
    app: &App,
    run: &Run,
    message: &Message,
) -> Result<Option<RoutineWork>> {
    let Some(routine) = message.cron_id.as_deref().and_then(|id| id.parse().ok()) else {
        return match message.answer {
            Some(_) => app.store.routine_work(run).await,
            None => Ok(None),
        };
    };
    let work = RoutineWork {
        routine,
        label: message.scheduled.clone().unwrap_or_default(),
        task: message.message.clone(),
        bot_id: message.bot_id.clone(),
        stands_alone: active(&app.store, routine).await?.is_none(),
    };
    app.store.keep_routine_work(run, &work).await?;
    Ok(Some(work))
}

/// `routine`, if it is saved and turned on.
async fn active(store: &Store, routine: Uuid) -> Result<Option<CronJob>> {
    let job = store.cron_job(routine, None).await?;
    Ok(job.filter(|job| job.enabled))
}

/// The routines whose waiting work is being started, so two signals never start it twice.
#[derive(Default)]
pub(crate) struct Resuming(Mutex<HashSet<Uuid>>);

struct ResumingGuard<'a> {
    resuming: &'a Resuming,
    routine: Uuid,
}

impl Resuming {
    fn take(&self, routine: Uuid) -> Option<ResumingGuard<'_>> {
        let free = crate::lock(&self.0).insert(routine);

        // Built only when free: dropping a guard frees the routine.
        free.then(|| ResumingGuard {
            resuming: self,
            routine,
        })
    }
}

impl Drop for ResumingGuard<'_> {
    fn drop(&mut self) {
        crate::lock(&self.resuming.0).remove(&self.routine);
    }
}

/// Starts the runs of `user` that waited for their Mac, if it can be used now. One that has not
/// said yet what it allows starts them once it does. Each starts on its own, as one may have to
/// wait for its chat.
pub(crate) async fn resume_on_mac(app: &Arc<App>, user: &Arc<User>) {
    if !app.runs_routines_of(user.id()) {
        return;
    }

    let until = WaitFor::MacConnected;
    let routines = match user.waiting_routines(until).await {
        Ok(routines) => routines,
        Err(error) => {
            log::warn!("unable to read the routines waiting for the Mac: {error:#}; user={user}");
            return;
        }
    };

    for routine in routines {
        tokio::spawn(resume_logged(app.clone(), user.clone(), until, routine));
    }
}

/// [`resume`], with its error logged. Boxed, as a run's end resumes waiting runs, which would
/// make the future's type contain itself.
fn resume_logged(
    app: Arc<App>,
    user: Arc<User>,
    until: WaitFor,
    routine: Uuid,
) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        if let Err(error) = resume(&app, &user, until, routine).await {
            log::warn!("unable to resume a waiting routine: {error:#}; job_id={routine}");
        }
    })
}

/// Starts one run for all that `routine` left to do. The waits stay until it started.
async fn resume(app: &Arc<App>, user: &Arc<User>, until: WaitFor, routine: Uuid) -> Result<()> {
    let Some(_guard) = app.resuming.take(routine) else {
        return Ok(());
    };
    let waits = user.routine_waits(until, routine).await?;
    let Some(last) = waits.last() else {
        return Ok(());
    };

    let job = match active(&app.store, routine).await? {
        // A digest's own row holds no task.
        Some(job) if digest::is_digest(&job) => CronJob {
            task: last.task.clone(),
            ..job
        },
        Some(job) => job,
        None if last.stands_alone => alone(user, last),
        None => {
            log::info!("waiting routine dropped, it is off; job_id={routine}");
            return user.delete_routine_waits(&waits).await;
        }
    };

    let task = task(&job.task, &waits);
    let task = cron::Task {
        text: &task,
        outside: false,
        read_shared: waits.iter().any(|wait| wait.read_shared),
    };
    let run = cron::submit(app, user, &job, task, cron::Start::Due).await?;

    // Without a run the server is stopping, or the routine was turned off: the next link decides.
    if run.is_some() {
        log::info!("waiting routine resumed; job_id={routine}");
        user.delete_routine_waits(&waits).await?;
    }

    Ok(())
}

/// The job of a run whose routine is gone, such as a one-time reminder.
fn alone(user: &User, wait: &RoutineWait) -> CronJob {
    CronJob {
        id: wait.routine,
        schedule: JobSchedule::Once(wait.created_at),
        task: wait.task.clone(),
        enabled: true,
        once: true,
        metadata: json!({
            "user_id": user.id(),
            "label": wait.label,
            "session_id": wait.chat.to_string(),
            "bot_id": wait.bot_id,
        }),
        created_at: wait.created_at,
        last_run: None,
    }
}

/// What the run that carries on is told: the task, and what earlier runs left.
fn task(task: &str, waits: &[RoutineWait]) -> String {
    let mut text = format!(
        "{task}\n\nThis run finishes earlier work on this task, which needed the user's Mac while \
         it was not connected. The Mac is connected now. Do only what is left, and do not repeat \
         what is done. Your notes from then:"
    );

    for wait in waits {
        let _ = write!(
            text,
            "\n\n{}: {}",
            wait.created_at.format("%Y-%m-%d %H:%M UTC"),
            wait.left_to_do
        );
    }

    text
}
