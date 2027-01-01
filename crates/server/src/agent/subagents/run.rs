//! Runs one sub-agent until it decides, runs out of turns, tokens or time, or stops.

use super::{
    Kind, Spec, Subagents,
    decision::{self, DecisionTool, Slot},
};
use crate::{
    agent::{
        metering::{ForJob, current_work},
        tool_attachments,
    },
    lock,
};
use anyhow::anyhow;
use flashmind::{
    core::{
        Agent, AgentRun, AgentStatus, CancellationToken, Conversation, ConversationEntry,
        INTERRUPTED_TURN, RunBoundary, subagent::Activity,
    },
    types::{AgentEvent, AgentInput, SessionId, ToolRegistry},
};
use futures::FutureExt;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio::sync::{Notify, mpsc};

/// Why a run ended without a decision.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    #[error("used {used} tokens, over its budget of {budget}")]
    OverBudget { used: u64, budget: u64 },
    #[error("ended without a decision")]
    NoDecision,
    #[error("was cancelled")]
    Cancelled,
    /// The model or the agent loop failed, including hitting the turn limit.
    #[error("failed: {0}")]
    Failed(String),
}

/// A way for the caller to follow and stop a run.
#[derive(Clone, Default)]
pub struct Watch {
    pub cancel: CancellationToken,
    /// Gets every event of the run as it happens, when set.
    pub events: Option<mpsc::UnboundedSender<AgentEvent>>,
}

/// How a run that did not fail ended.
#[derive(Debug, PartialEq)]
pub enum Ended<D> {
    Decided(D),
    /// It stopped with this reply and no decision.
    Replied(String),
}

struct State {
    queue: VecDeque<ConversationEntry>,
    active: bool,
    closed: bool,
    cancel: CancellationToken,
    activity: Activity,
    status: AgentStatus,
}

struct SharedSession {
    state: Mutex<State>,
    wake: Notify,
    changed: Notify,
    events: mpsc::UnboundedSender<AgentEvent>,
}

fn new_activity() -> Activity {
    let now = Instant::now();
    Activity {
        started: now,
        last_event: now,
        last_tool: None,
        tool_calls: 0,
    }
}

fn note_activity(activity: &mut Activity, event: &AgentEvent) {
    activity.last_event = Instant::now();

    if let AgentEvent::ToolStart { name, .. } = event {
        activity.last_tool = Some(name.clone());
        activity.tool_calls += 1;
    }
}

impl SharedSession {
    fn new(initial: ConversationEntry, events: mpsc::UnboundedSender<AgentEvent>) -> Arc<Self> {
        let mut queue = VecDeque::with_capacity(1);
        queue.push_back(initial);
        Arc::new(Self {
            state: Mutex::new(State {
                queue,
                active: false,
                closed: false,
                cancel: CancellationToken::new(),
                activity: new_activity(),
                status: AgentStatus::Running { turn: 0 },
            }),
            wake: Notify::new(),
            changed: Notify::new(),
            events,
        })
    }

    fn send(&self, entry: ConversationEntry) -> anyhow::Result<()> {
        if !entry.is_user() {
            anyhow::bail!("a follow-up must be a user message");
        }

        {
            let mut state = lock(&self.state);

            if state.closed {
                anyhow::bail!("agent conversation is closed");
            }

            state.queue.push_back(entry);

            if !state.active {
                state.status = AgentStatus::Running { turn: 0 };
            }
        }

        self.wake.notify_one();
        Ok(())
    }

    fn status(&self) -> AgentStatus {
        lock(&self.state).status.clone()
    }

    fn activity(&self) -> Activity {
        lock(&self.state).activity.clone()
    }

    fn is_finished(&self) -> bool {
        self.status().is_finished()
    }

    fn cancel(&self) {
        {
            let mut state = lock(&self.state);
            let had_queued = !state.queue.is_empty();
            state.queue.clear();

            if state.active {
                state.cancel.cancel();
                return;
            }

            if !had_queued {
                return;
            }

            state.status = AgentStatus::Cancelled;
            let _ = self.events.send(AgentEvent::Cancelled);
        }

        self.changed.notify_waiters();
    }

    fn close(&self) {
        self.cancel();
        lock(&self.state).closed = true;
        self.wake.notify_one();
    }

    async fn wait(&self) -> anyhow::Result<String> {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();

            match self.status() {
                AgentStatus::Running { .. } => changed.await,
                AgentStatus::Completed { result } => return Ok(result),
                AgentStatus::Failed { error } => anyhow::bail!("{error}"),
                AgentStatus::Cancelled => anyhow::bail!("agent cancelled"),
            }
        }
    }
}

/// Shared handle to steer, inspect or cancel a retained sub-agent conversation.
#[derive(Clone)]
pub struct SessionControl {
    shared: Arc<SharedSession>,
}

impl SessionControl {
    /// Queues `message` as a user follow-up in the sub-agent's conversation, steering a
    /// running response after its current step or resuming an idle conversation with its history.
    pub fn follow_up(&self, message: String) -> anyhow::Result<()> {
        self.shared.send(ConversationEntry::user(message))
    }

    pub fn status(&self) -> AgentStatus {
        self.shared.status()
    }

    pub fn activity(&self) -> Activity {
        self.shared.activity()
    }

    pub fn is_finished(&self) -> bool {
        self.shared.is_finished()
    }

    pub fn cancel(&self) {
        self.shared.cancel();
    }
}

/// A running sub-agent's conversation; its background task owns the agent loop.
pub struct Session<D = ()> {
    shared: Arc<SharedSession>,
    events: mpsc::UnboundedReceiver<AgentEvent>,
    slot: Slot<D>,
    names: Vec<&'static str>,
    kind: &'static Kind,
    user: String,
    server_stop: CancellationToken,
}

/// Stops the agent when the run ends, or its caller is cancelled mid-run.
impl<D> Drop for Session<D> {
    fn drop(&mut self) {
        self.shared.close();
    }
}

impl<D> Session<D> {
    /// Handle to steer, inspect or stop this sub-agent while [`Self::follow`] runs.
    pub fn control(&self) -> SessionControl {
        SessionControl {
            shared: self.shared.clone(),
        }
    }

    /// Watches this session until idle: its latest decision, or its last reply.
    /// Limits count from this call.
    pub async fn follow(&mut self, watch: &Watch) -> Result<Ended<D>, Failure>
    where
        D: Send + 'static,
    {
        let Session {
            shared,
            events,
            slot,
            names,
            kind,
            user,
            server_stop,
        } = self;
        let mut decided = None;
        let mut used: u64 = 0;
        let ended = loop {
            // Biased so the events a run sent before it ended are read
            // before its end: a run over budget fails even if it finished.
            tokio::select! {
                biased;
                _ = server_stop.cancelled() => break Err(Failure::Cancelled),
                _ = watch.cancel.cancelled() => break Err(Failure::Cancelled),
                event = events.recv() => {
                    let Some(event) = event else { continue };

                    match &event {
                        AgentEvent::Usage(usage) => {
                            // Summed per report; a provider that reports more
                            // than once per call only makes the guard stricter.
                            used += u64::from(usage.prompt_tokens)
                                + u64::from(usage.completion_tokens);
                            if let Some(budget) = kind.max_tokens
                                && used > budget
                            {
                                if let Some(sink) = &watch.events {
                                    let _ = sink.send(event);
                                }
                                break Err(Failure::OverBudget { used, budget });
                            }
                        }
                        AgentEvent::ToolResult { name, .. } => {
                            if names.contains(&name.as_str())
                                && let Some(decision) = decision::take(slot)
                            {
                                if let Some(sink) = &watch.events {
                                    let _ = sink.send(event);
                                }
                                // Done: no model call after the decision.
                                decided = Some(decision);
                                shared.cancel();
                                continue;
                            }
                        }
                        _ => {}
                    }

                    if let Some(sink) = &watch.events {
                        let _ = sink.send(event);
                    }
                }
                done = shared.wait() => break match done {
                    Ok(reply) => Ok(Some(reply)),
                    Err(_) if decided.is_some() => Ok(None),
                    Err(_) => match shared.status() {
                        AgentStatus::Failed { error } => Err(Failure::Failed(error)),
                        _ => Err(Failure::Cancelled),
                    },
                },
            }
        };

        while let Ok(event) = events.try_recv() {
            if let Some(sink) = &watch.events {
                let _ = sink.send(event);
            }
        }

        if ended.is_err() {
            shared.cancel();
        }
        // A decision stands even when the run went on past it.
        match (decided.or_else(|| decision::take(slot)), ended) {
            (Some(decided), _) => Ok(Ended::Decided(decided)),
            (None, Ok(Some(reply))) => Ok(Ended::Replied(reply)),
            (None, Ok(None)) => Err(Failure::NoDecision),
            (None, Err(failure)) => {
                log::info!("subagents: {} ended: {failure}; user={user}", kind.name);
                Err(failure)
            }
        }
    }
}

async fn next_message(shared: &SharedSession) -> Option<(ConversationEntry, CancellationToken)> {
    loop {
        let notified = shared.wake.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();

        {
            let mut state = lock(&shared.state);

            if let Some(entry) = state.queue.pop_front() {
                state.active = true;
                state.activity = new_activity();
                return Some((entry, state.cancel.clone()));
            }

            if state.closed {
                return None;
            }
        }

        notified.await;
    }
}

fn emit(
    shared: &SharedSession,
    turn_count: &mut usize,
    outcome: &mut AgentStatus,
    event: AgentEvent,
) {
    let mut next_status = None;

    match &event {
        AgentEvent::ToolResult { .. } => {
            *turn_count += 1;
            next_status = Some(AgentStatus::Running { turn: *turn_count });
        }
        AgentEvent::Done(text) => {
            *outcome = AgentStatus::Completed {
                result: text.clone(),
            };
        }
        AgentEvent::Error(error) => {
            *outcome = AgentStatus::Failed {
                error: error.clone(),
            };
        }
        _ => {}
    }

    {
        let mut state = lock(&shared.state);
        note_activity(&mut state.activity, &event);

        if let Some(status) = next_status {
            state.status = status;
        }
    }

    if !matches!(event, AgentEvent::ToolMedia { .. }) {
        let _ = shared.events.send(event);
    }
}

/// Receives a sub-agent's active conversation snapshot whenever it advances.
pub trait TranscriptSink: Send + Sync {
    fn save(&self, entries: &[ConversationEntry]);
}

fn save_transcript(sink: Option<&dyn TranscriptSink>, conversation: &Conversation) {
    if let Some(sink) = sink {
        sink.save(conversation.entries());
    }
}

async fn run_response(
    shared: &SharedSession,
    agent: &mut Agent,
    conversation: &mut Conversation,
    transcripts: Option<&dyn TranscriptSink>,
    cancel: CancellationToken,
) -> AgentStatus {
    let run_cancel = cancel.child_token();
    let _guard = run_cancel.clone().drop_guard();
    let mut outcome = AgentStatus::Completed {
        result: String::new(),
    };
    let mut turn_count = 0;
    let mut run = AgentRun::new(conversation, AgentInput::Resume, None);

    loop {
        let boundary = {
            let mut step = run.advance(agent, conversation, &run_cancel);

            while let Some(event) = step.next().await {
                emit(shared, &mut turn_count, &mut outcome, event);
            }

            step.take_result()
                .unwrap_or_else(|| Err(anyhow!("Agent step ended without a result")))
        };

        match boundary {
            Ok(RunBoundary::BeforeModel) => {
                tool_attachments::prune_tool_images(conversation);
            }
            Ok(RunBoundary::Checkpoint(_)) => {
                tool_attachments::prune_tool_images(conversation);
                save_transcript(transcripts, conversation);
            }
            Ok(RunBoundary::Settling) => {}
            Ok(RunBoundary::Tools(calls)) => {
                let mut interrupted = false;

                for batch in agent.tool_batches(&calls) {
                    let completed = {
                        let mut execution = agent.execute_tool_batch(&batch, &run_cancel);

                        while let Some(event) = execution.next().await {
                            emit(shared, &mut turn_count, &mut outcome, event);
                        }

                        execution.take_result().unwrap_or_default()
                    };

                    for done in completed {
                        interrupted |= done.result.is_interrupt();

                        for event in done.finish(conversation) {
                            emit(shared, &mut turn_count, &mut outcome, event);
                        }
                    }

                    tool_attachments::prune_tool_images(conversation);
                    save_transcript(transcripts, conversation);

                    if interrupted || run_cancel.is_cancelled() {
                        break;
                    }
                }

                if interrupted && !run_cancel.is_cancelled() {
                    run.finish(conversation);
                    let content = conversation
                        .last_assistant_content()
                        .unwrap_or_default()
                        .to_owned();
                    emit(
                        shared,
                        &mut turn_count,
                        &mut outcome,
                        AgentEvent::Done(content),
                    );
                    break;
                }
            }
            Ok(RunBoundary::Done(content)) => {
                emit(
                    shared,
                    &mut turn_count,
                    &mut outcome,
                    AgentEvent::Done(content),
                );
                break;
            }
            Err(error) => {
                if run_cancel.is_cancelled() {
                    conversation.add(ConversationEntry::system_message(INTERRUPTED_TURN));
                }

                run.finish(conversation);
                emit(
                    shared,
                    &mut turn_count,
                    &mut outcome,
                    AgentEvent::Error(error.to_string()),
                );
                break;
            }
        }
    }

    tool_attachments::prune_tool_images(conversation);
    save_transcript(transcripts, conversation);
    outcome
}

async fn drive_subagent(
    shared: Arc<SharedSession>,
    mut agent: Agent,
    mut conversation: Conversation,
    transcripts: Option<Arc<dyn TranscriptSink>>,
) {
    while let Some((entry, cancel)) = next_message(&shared).await {
        conversation.add(entry);
        tool_attachments::prune_tool_images(&mut conversation);
        save_transcript(transcripts.as_deref(), &conversation);
        let mut outcome = run_response(
            &shared,
            &mut agent,
            &mut conversation,
            transcripts.as_deref(),
            cancel.clone(),
        )
        .await;

        {
            let mut state = lock(&shared.state);
            state.active = false;
            let cancelled = cancel.is_cancelled();

            if cancelled {
                outcome = AgentStatus::Cancelled;
            }

            state.cancel = CancellationToken::new();
            state.status = if state.queue.is_empty() {
                outcome
            } else {
                AgentStatus::Running { turn: 0 }
            };

            if cancelled {
                let _ = shared.events.send(AgentEvent::Cancelled);
            }
        }

        shared.changed.notify_waiters();
    }
}

impl Subagents {
    /// Runs `spec` and returns its decision, failing with [`Failure::NoDecision`] without one.
    pub async fn run<D: Send + 'static>(&self, user: &str, spec: Spec<D>) -> Result<D, Failure> {
        match self.run_or_reply(user, spec).await? {
            Ended::Decided(decided) => Ok(decided),
            Ended::Replied(_) => Err(Failure::NoDecision),
        }
    }

    /// Runs `spec` and returns its decision, or its last reply.
    pub async fn run_or_reply<D: Send + 'static>(
        &self,
        user: &str,
        spec: Spec<D>,
    ) -> Result<Ended<D>, Failure> {
        let watch = spec.watch.clone().unwrap_or_default();
        let mut session = self.open(user, spec).await?;
        session.follow(&watch).await
    }

    /// Starts `spec` and keeps its conversation; [`Session::follow`] watches it.
    pub async fn open<D: Send + 'static>(
        &self,
        user: &str,
        spec: Spec<D>,
    ) -> Result<Session<D>, Failure> {
        self.open_saved(user, spec, Vec::new(), None).await
    }

    /// [`Self::open`] from the saved conversation `history`, telling `transcripts` the
    /// conversation as it grows.
    pub async fn open_saved<D: Send + 'static>(
        &self,
        user: &str,
        spec: Spec<D>,
        history: Vec<ConversationEntry>,
        transcripts: Option<Arc<dyn TranscriptSink>>,
    ) -> Result<Session<D>, Failure> {
        let Spec {
            kind,
            model,
            routing,
            tools,
            decisions,
            task,
            context,
            watch: _,
            gate,
        } = spec;
        let slot: Slot<D> = Arc::new(Mutex::new(None));
        let mut registry = ToolRegistry::new();

        for tool in tools {
            registry.register(tool);
        }

        let names: Vec<&'static str> = decisions.iter().map(|d| d.name).collect();

        for decision in decisions {
            registry.register(Arc::new(DecisionTool {
                decision,
                slot: slot.clone(),
            }));
        }

        crate::agent::tool_cost::log(kind.name, &registry);

        if let Some(gate) = gate {
            registry.set_gate(gate);
        }

        let mut llm = self
            .llm
            .with_model(model.model.clone())
            .with_user(user)
            .with_reasoning(model.thinking)
            .with_session_id(SessionId::new());
        llm.provider_preferences = routing;
        let task = match context {
            Some(context) => format!("{context}\n\n{task}"),
            None => task,
        };
        let (events, received) = mpsc::unbounded_channel();
        // The agent runs in a task of its own, so its calls take the caller's work here.
        let provider = Arc::new(ForJob::new(self.provider.clone(), current_work(), user));
        let agent = Agent::builder(provider)
            .tools(registry)
            .llm(llm)
            .build()
            .await;
        let mut conversation = Conversation::with_system(kind.instructions);
        conversation.replay(history);
        let shared = SharedSession::new(ConversationEntry::user(task), events);
        let runner = shared.clone();
        tokio::spawn(async move {
            if std::panic::AssertUnwindSafe(drive_subagent(
                runner.clone(),
                agent,
                conversation,
                transcripts,
            ))
                .catch_unwind()
                .await
                .is_err()
            {
                {
                    let mut state = lock(&runner.state);
                    state.active = false;
                    state.closed = true;
                    state.queue.clear();
                    state.status = AgentStatus::Failed {
                        error: "agent task panicked".into(),
                    };
                }
                runner.changed.notify_waiters();
            }
        });
        Ok(Session {
            shared,
            events: received,
            slot,
            names,
            kind,
            user: user.to_owned(),
            server_stop: self.stop.clone(),
        })
    }
}
