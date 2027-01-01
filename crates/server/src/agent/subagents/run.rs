//! Runs one sub-agent until it decides, runs out of turns, tokens or time, or stops.

use super::{
    Kind, Spec, Subagents,
    decision::{self, DecisionTool, Slot},
};
use crate::agent::metering::{ForJob, current_work};
use flashmind::{
    core::{
        AgentHandle, AgentManager, AgentStatus, CancellationToken, ConversationEntry, SpawnBuilder,
        subagent::Activity,
    },
    types::{AgentEvent, SessionId, ToolRegistry},
};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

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

/// Shared handle to steer, inspect or cancel a retained sub-agent conversation.
#[derive(Clone)]
pub struct SessionControl {
    manager: Arc<AgentManager>,
    handle: Arc<AgentHandle>,
}

impl SessionControl {
    /// Queues `message` as a user follow-up in the sub-agent's conversation, steering a
    /// running response after its current step or resuming an idle conversation with its history.
    pub fn follow_up(&self, message: String) -> anyhow::Result<()> {
        self.manager
            .follow_up(self.handle.id, ConversationEntry::user(message))
    }

    pub fn status(&self) -> AgentStatus {
        self.handle.status()
    }

    pub fn activity(&self) -> Activity {
        self.handle.activity()
    }

    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }

    pub fn cancel(&self) {
        self.handle.cancel();
    }
}

/// A running sub-agent's conversation; its manager owns the agent loop.
pub struct Session<D = ()> {
    /// Held so the agent loop lives as long as the session.
    manager: Arc<AgentManager>,
    handle: Arc<AgentHandle>,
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
        self.handle.cancel();
    }
}

impl<D> Session<D> {
    /// Handle to steer, inspect or stop this sub-agent while [`Self::follow`] runs.
    pub fn control(&self) -> SessionControl {
        SessionControl {
            manager: self.manager.clone(),
            handle: self.handle.clone(),
        }
    }

    /// Watches this session until idle: its latest decision, or its last reply.
    /// Limits count from this call.
    pub async fn follow(&mut self, watch: &Watch) -> Result<Ended<D>, Failure>
    where
        D: Send + 'static,
    {
        let Session {
            handle,
            events,
            slot,
            names,
            kind,
            user,
            server_stop,
            ..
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
                    let Some(AgentEvent::SpawnedEvent { event, .. }) = event else { continue };

                    if let Some(sink) = &watch.events {
                        let _ = sink.send((*event).clone());
                    }

                    match *event {
                        AgentEvent::Usage(usage) => {
                            // Summed per report; a provider that reports more
                            // than once per call only makes the guard stricter.
                            used += u64::from(usage.prompt_tokens)
                                + u64::from(usage.completion_tokens);
                            if let Some(budget) = kind.max_tokens
                                && used > budget
                            {
                                break Err(Failure::OverBudget { used, budget });
                            }
                        }
                        AgentEvent::ToolResult { name, .. } => {
                            if names.contains(&name.as_str())
                                && let Some(decision) = decision::take(slot)
                            {
                                // Done: no model call after the decision.
                                decided = Some(decision);
                                handle.cancel();
                                continue;
                            }
                        }
                        _ => {}
                    }
                }
                done = handle.wait() => break match done {
                    Ok(reply) => Ok(Some(reply)),
                    Err(_) if decided.is_some() => Ok(None),
                    Err(_) => match handle.status() {
                        AgentStatus::Failed { error } => Err(Failure::Failed(error)),
                        _ => Err(Failure::Cancelled),
                    },
                },
            }
        };

        while let Ok(event) = events.try_recv() {
            if let AgentEvent::SpawnedEvent { event, .. } = event
                && let Some(sink) = &watch.events
            {
                let _ = sink.send(*event);
            }
        }

        if ended.is_err() {
            handle.cancel();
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
        let manager = Arc::new(AgentManager::new(1, 1).with_event_sender(events));
        // The agent runs in a task of its own, so its calls take the caller's work here.
        let provider = Arc::new(ForJob::new(self.provider.clone(), current_work(), user));
        let builder = SpawnBuilder::new(task, provider)
            .system_prompt(kind.instructions)
            .llm(llm)
            .tools(registry);
        let spawned = manager.spawn(builder).await;
        let handle = match spawned.and_then(|id| manager.conversation(id)) {
            Ok(handle) => handle,
            Err(error) => return Err(Failure::Failed(format!("{error:#}"))),
        };
        Ok(Session {
            manager,
            handle,
            events: received,
            slot,
            names,
            kind,
            user: user.to_owned(),
            server_stop: self.stop.clone(),
        })
    }
}
