//! Runs the watchers: a minute sweep plus wakes from ended tasks, a few reviews at a time.

use super::{
    WatcherKind, WatchersConfig,
    transcript::{BUDGET, Transcript, transcript},
    trigger::{self, Cause, MAX_FAILURES, Timing},
};
use crate::agent::{
    metering::{as_agent, for_job},
    shared_chat::{Results, learning_note},
};
use crate::{
    account::user::User,
    app::{App, TurnKind},
    lock,
    memory::starters::Generator,
    store::{SessionRef, StoredBody, StoredMessage},
};
use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use chrono::{DateTime, TimeDelta, Utc};
use flashmind::{
    core::EntryKind,
    types::{AgentLlmConfig, ReasoningLevel},
};
use futures::FutureExt;
use std::{
    collections::{HashMap, HashSet},
    panic::AssertUnwindSafe,
    sync::{Arc, Mutex, OnceLock, Weak},
    time::Duration,
};
use tokio::{
    sync::{Semaphore, mpsc},
    task::{self, JoinError, JoinSet},
    time::{MissedTickBehavior, interval, timeout},
};
use tokio_util::task::AbortOnDropHandle;
use uuid::Uuid;

/// How many ended tasks may wait for a read; more are read once quiet.
const WAKES: usize = 64;
/// Chats asked for by tasks that wait for a free watcher at most.
const WOKEN_MAX: usize = 256;
/// The most messages one review loads.
const MAX_MESSAGES: i64 = 400;

#[async_trait]
pub(crate) trait Watcher: Send + Sync {
    fn kind(&self) -> WatcherKind;

    /// Whether the new `messages` are worth a review; if not they are marked read. The memory
    /// keeper has read the chat up to `kept`.
    fn worth_reading(&self, _messages: &[StoredMessage], _kept: Option<DateTime<Utc>>) -> bool {
        true
    }

    /// Reads `review` and acts on it. An error keeps the watcher's place.
    async fn review(&self, review: &Review<'_>) -> Result<()>;
}

/// What one review reads and works with.
pub(crate) struct Review<'a> {
    pub app: &'a Arc<App>,
    pub user: &'a Arc<User>,
    pub chat: Uuid,
    pub transcript: &'a Transcript,
    /// The `learning_note` of what it reads.
    pub shared_note: Option<String>,
    /// Completions on the watcher's own model, metered to the user.
    pub generator: Generator<'a>,
}

/// How the watchers run.
#[derive(Clone)]
pub struct Settings {
    pub timing: Timing,
    /// How often ready chats are looked for.
    pub sweep_every: Duration,
    /// Older chats and messages are left alone, so the first sweep skips history.
    pub lookback: Duration,
    /// Reviews running at once across the server.
    pub concurrency: usize,
    pub watchers: Vec<WatcherSettings>,
}

/// One watcher's model and time limit.
#[derive(Clone)]
pub struct WatcherSettings {
    pub kind: WatcherKind,
    pub llm: AgentLlmConfig,
    pub timeout: Duration,
}

impl Settings {
    /// From the config, with `base`'s provider routing for every model.
    pub fn new(config: &WatchersConfig, base: &AgentLlmConfig) -> Self {
        let watchers = WatcherKind::ALL
            .into_iter()
            .filter(|kind| config.watcher(*kind).enabled)
            .map(|kind| {
                let mut llm = AgentLlmConfig::new(config.model(kind).clone());
                llm.provider_preferences = base.provider_preferences.clone();
                WatcherSettings {
                    kind,
                    llm,
                    timeout: Duration::from_secs(config.watcher(kind).timeout_secs),
                }
            })
            .collect();
        Self {
            timing: Timing {
                quiet: delta(config.quiet()),
                retry: TimeDelta::minutes(10),
            },
            sweep_every: Duration::from_secs(60),
            lookback: Duration::from_secs(2 * 24 * 60 * 60),
            concurrency: config.concurrency.max(1),
            watchers,
        }
    }
}

fn delta(duration: Duration) -> TimeDelta {
    TimeDelta::from_std(duration).unwrap_or(TimeDelta::MAX)
}

/// A task that ended in `chat`.
struct Wake {
    user: String,
    chat: Uuid,
}

/// The app's handle on the running watchers.
#[derive(Default)]
pub struct Hub {
    running: Mutex<Option<Running>>,
    /// The watchers that run, once started.
    kinds: OnceLock<Vec<WatcherKind>>,
}

/// The task that runs the watchers, stopped when dropped.
struct Running {
    wakes: mpsc::Sender<Wake>,
    _task: AbortOnDropHandle<()>,
}

impl Hub {
    /// Asks for `chat` to be read now that a task in it ended. No-op before `start`.
    pub fn task_ended(&self, user: &str, chat: Uuid) {
        let running = lock(&self.running);
        let Some(running) = running.as_ref() else {
            return;
        };
        let wake = Wake {
            user: user.to_owned(),
            chat,
        };

        if running.wakes.try_send(wake).is_err() {
            log::info!("watchers: too many ended tasks waiting; chat={chat} is read once quiet");
        }
    }

    /// Whether the watcher `kind` runs, for `user`'s chats.
    pub fn watches(&self, kind: WatcherKind) -> bool {
        self.kinds.get().is_some_and(|kinds| kinds.contains(&kind))
    }

    /// Stops the watchers; running reviews run again after the next start.
    pub fn stop(&self) {
        lock(&self.running).take();
    }
}

/// Starts the watchers. Starting again does nothing.
pub fn start(app: &Arc<App>, settings: Settings) {
    let mut running = lock(&app.watchers.running);

    if running.is_some() {
        return;
    }

    let (wakes, queue) = mpsc::channel(WAKES);
    let watchers = settings
        .watchers
        .iter()
        .map(|slot| (built_in(slot.kind), slot.clone()))
        .collect();
    let kinds = settings.watchers.iter().map(|slot| slot.kind).collect();
    let _ = app.watchers.kinds.set(kinds);
    let runner = Runner::new(app, settings, watchers);
    *running = Some(Running {
        wakes,
        _task: AbortOnDropHandle::new(tokio::spawn(run(runner, queue))),
    });
}

fn built_in(kind: WatcherKind) -> Arc<dyn Watcher> {
    match kind {
        WatcherKind::Memory => Arc::new(super::memory::MemoryWatcher),
        WatcherKind::Skills => Arc::new(super::skills::SkillsWatcher),
    }
}

async fn run(mut runner: Runner, mut queue: mpsc::Receiver<Wake>) {
    let mut ticks = interval(runner.settings.sweep_every);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            wake = queue.recv() => {
                let Some(wake) = wake else { return };
                runner.wake(wake.user, wake.chat);
                runner.tick(Utc::now()).await;
            }
            _ = ticks.tick() => runner.tick(Utc::now()).await,
            Some(done) = runner.running.join_next_with_id() => runner.ended(done),
        }
    }
}

/// One review to run.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Job {
    pub chat: Uuid,
    pub user: String,
    pub kind: WatcherKind,
    /// The last message the watcher read.
    pub after: i64,
    /// The chat's newest message when the job was planned.
    pub upto: i64,
}

/// Owns every review task and what they share.
pub(crate) struct Runner {
    app: Weak<App>,
    settings: Settings,
    watchers: Vec<(Arc<dyn Watcher>, WatcherSettings)>,
    limit: Arc<Semaphore>,
    /// The chat and watcher of each running review, by its task.
    busy: HashMap<task::Id, (Uuid, WatcherKind)>,
    /// Chats a task ended in, still to be read, with their user.
    woken: HashMap<Uuid, String>,
    pub(crate) running: JoinSet<()>,
}

impl Runner {
    pub(crate) fn new(
        app: &Arc<App>,
        settings: Settings,
        watchers: Vec<(Arc<dyn Watcher>, WatcherSettings)>,
    ) -> Self {
        Self {
            app: Arc::downgrade(app),
            limit: Arc::new(Semaphore::new(settings.concurrency)),
            settings,
            watchers,
            busy: HashMap::new(),
            woken: HashMap::new(),
            running: JoinSet::new(),
        }
    }

    fn wake(&mut self, user: String, chat: Uuid) {
        if self.woken.len() < WOKEN_MAX {
            self.woken.insert(chat, user);
        }
    }

    /// Frees the watcher of a review that ended, also by a panic.
    fn ended(&mut self, done: Result<(task::Id, ()), JoinError>) {
        let id = match done {
            Ok((id, ())) => id,
            Err(error) => {
                log::warn!("watchers: a review stopped: {error}");
                error.id()
            }
        };
        self.busy.remove(&id);
    }

    /// Starts every review ready at `now`, up to the limit.
    pub(crate) async fn tick(&mut self, now: DateTime<Utc>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let jobs = match self.plan(&app, now).await {
            Ok(jobs) => jobs,
            Err(error) => {
                log::warn!("watchers: unable to find chats to read: {error:#}");
                return;
            }
        };
        let mut waiting = HashSet::new();

        // One that ended meanwhile no longer holds its chat back.
        while let Some(done) = self.running.try_join_next_with_id() {
            self.ended(done);
        }

        for job in jobs {
            let key = (job.chat, job.kind);

            if self.busy.values().any(|busy| *busy == key) {
                continue;
            }

            let Ok(permit) = self.limit.clone().try_acquire_owned() else {
                waiting.insert(job.chat);
                continue;
            };
            let Some((watcher, slot)) = self
                .watchers
                .iter()
                .find(|(watcher, _)| watcher.kind() == job.kind)
                .cloned()
            else {
                continue;
            };
            let (app, lookback) = (app.clone(), self.settings.lookback);
            let review = self.running.spawn(async move {
                let _permit = permit;
                review(&app, watcher.as_ref(), &slot, &job, now, lookback).await;
            });
            self.busy.insert(review.id(), key);
        }
        // A woken chat stays only while a review it asked for could not start.
        self.woken.retain(|chat, _| waiting.contains(chat));
    }

    /// The reviews ready at `now`: quiet chats and chats whose tasks ended.
    async fn plan(&self, app: &Arc<App>, now: DateTime<Utc>) -> Result<Vec<Job>> {
        let since = now - delta(self.settings.lookback);
        let mut chats = app.store.watched_chats(since).await?;
        let mut causes: HashMap<Uuid, Cause> = HashMap::new();

        for (chat, user) in &self.woken {
            causes.insert(*chat, Cause::TaskEnded);

            if chats.iter().any(|found| found.chat == *chat) {
                continue;
            }

            if let Some(found) = app.store.watched_chat(user, *chat).await? {
                chats.push(found);
            }
        }

        let ids: Vec<Uuid> = chats.iter().map(|chat| chat.chat).collect();
        let states = app.store.watcher_states(&ids).await?;
        let timing = self.settings.timing;
        let mut jobs = Vec::new();

        for chat in &chats {
            let cause = causes.get(&chat.chat).copied().unwrap_or(Cause::Sweep);

            for (watcher, _) in &self.watchers {
                let kind = watcher.kind();
                let state = states.get(&(chat.chat, kind));

                if trigger::due(chat, state, cause, now, timing) {
                    jobs.push(Job {
                        chat: chat.chat,
                        user: chat.user.clone(),
                        kind,
                        after: state.map_or(0, |state| state.reviewed_seq),
                        upto: chat.last_seq,
                    });
                }
            }
        }

        Ok(jobs)
    }
}

/// Runs one review and moves its watcher's place, or counts a failure (moving on after `MAX_FAILURES`).
async fn review(
    app: &Arc<App>,
    watcher: &dyn Watcher,
    slot: &WatcherSettings,
    job: &Job,
    now: DateTime<Utc>,
    lookback: Duration,
) {
    let kind: &str = job.kind.into();
    let (chat, user) = (job.chat, &job.user);
    let attempt = timeout(
        slot.timeout,
        attempt(app, watcher, slot, job, now, lookback),
    );
    // A panic counts as a failure, so a broken watcher backs off too.
    match AssertUnwindSafe(attempt).catch_unwind().await {
        Ok(Ok(Ok(read))) => {
            if let Err(error) = app.store.mark_watched(chat, job.kind, read, now).await {
                log::warn!(
                    "watchers: unable to keep the {kind} watcher's place: {error:#}; chat={chat}"
                );
            }

            return;
        }
        Ok(Ok(Err(error))) => {
            log::warn!("watchers: the {kind} watcher failed: {error:#}; user={user} chat={chat}");
        }
        Ok(Err(_)) => {
            log::warn!("watchers: the {kind} watcher timed out; user={user} chat={chat}");
        }
        Err(_) => {
            log::error!("watchers: the {kind} watcher panicked; user={user} chat={chat}");
        }
    }

    let failures = match app.store.watch_failed(chat, job.kind, now).await {
        Ok(failures) => failures,
        Err(error) => {
            log::warn!("watchers: unable to count a failure: {error:#}; chat={chat}");
            return;
        }
    };

    if failures >= MAX_FAILURES {
        // What it could not read is given up on, up to where the chat was.
        log::warn!(
            "watchers: the {kind} watcher gave up after {failures} failures; chat={chat} upto={}",
            job.upto
        );

        if let Err(error) = app.store.mark_watched(chat, job.kind, job.upto, now).await {
            log::warn!("watchers: unable to move the {kind} watcher on: {error:#}; chat={chat}");
        }
    }
}

/// Hands what `job` covers to `watcher` and returns the last message read.
async fn attempt(
    app: &Arc<App>,
    watcher: &dyn Watcher,
    slot: &WatcherSettings,
    job: &Job,
    now: DateTime<Utc>,
    lookback: Duration,
) -> Result<i64> {
    let since = now - delta(lookback);
    let messages = app
        .store
        .chat_messages_after(job.chat, job.after, since, MAX_MESSAGES)
        .await?;
    let Some(first) = messages.first() else {
        // Only messages older than the lookback were left.
        return Ok(job.upto);
    };

    let session = SessionRef {
        user: job.user.clone(),
        id: job.chat,
    };
    let kept = app.store.memory_watermark(&session).await?;

    if !watcher.worth_reading(&messages, kept) {
        return Ok(messages.last().map_or(job.upto, |message| message.id));
    }

    let user = app
        .user(&job.user)
        .ok_or_else(|| anyhow!("the user is not started"))?;
    let arguments = if messages
        .iter()
        .any(|message| matches!(message.body, StoredBody::Tool { .. }))
    {
        tool_arguments(&user, job.chat).await?
    } else {
        HashMap::new()
    };
    let shared = app.store.read_shared_before(first).await?;
    let transcript = transcript(&messages, &arguments, Results::after(shared), BUDGET);
    let shared_from = user.shared_from(job.chat).await?;
    // Each turn after a marked one is marked too, so the last one read tells for all.
    let repeats_shared = app.store.repeats_shared(transcript.last_seq).await?;
    let model_job = match watcher.kind() {
        WatcherKind::Memory => TurnKind::Background,
        WatcherKind::Skills => TurnKind::SkillReviewer,
    };
    let llm = background_llm(app, user.id(), model_job, &slot.llm);
    let review = Review {
        app,
        user: &user,
        chat: job.chat,
        transcript: &transcript,
        shared_note: learning_note(shared_from.as_deref(), repeats_shared),
        generator: Generator {
            reasoning: app
                .thinking_pick(user.id(), model_job)
                .unwrap_or(ReasoningLevel::Low),
            ..app.generator_on(user.id(), &llm)
        },
    };
    let reviewing = for_job(model_job.into(), watcher.review(&review));
    as_agent(watcher.kind().into(), reviewing).await?;
    Ok(transcript.last_seq)
}

/// `llm` on `user`'s pick for the watcher's job when they made one.
fn background_llm(app: &App, user: &str, job: TurnKind, llm: &AgentLlmConfig) -> AgentLlmConfig {
    let mut llm = llm.clone();

    llm.model = match app.job_pick(user, job) {
        Some(model) => model,
        None => app.runnable(user, &llm.model, job),
    };

    llm
}

/// The arguments of each tool call the chat's context still holds, by call id.
async fn tool_arguments(user: &User, chat: Uuid) -> Result<HashMap<String, String>> {
    let context = user.context(chat).await.context("loading the chat")?;
    let mut arguments = HashMap::new();

    for entry in context
        .iter()
        .flat_map(|context| context.conversation.entries())
    {
        if let EntryKind::Assistant {
            tool_calls: Some(calls),
            ..
        } = &entry.kind
        {
            for call in calls {
                arguments.insert(call.id.clone(), call.arguments.to_string());
            }
        }
    }

    Ok(arguments)
}
