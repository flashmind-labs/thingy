//! A turn's model loop that takes the messages the user sends while it runs.
//!
//! It is flashmind's own loop (`Agent::start`), driven step by step so the
//! messages go in where the run pauses before a model request: after the
//! tool calls running now finish, or when the model would end the turn.

use super::{
    super::agents,
    attached::{Describing, Reader, Reading},
    mentions,
};
use crate::{
    agent::{live::LiveRun, tool_attachments},
    protocol::{Mention, Upload},
};
use anyhow::anyhow;
use chrono::{DateTime, TimeDelta, Utc};
use flashmind::{
    core::{
        Agent, AgentRun, CancellationToken, Checkpoint, Conversation, ConversationEntry, EntryKind,
        RunBoundary,
    },
    types::{AgentEvent, AgentInput, TurnUsage},
};
use futures::Stream;
use std::mem;

/// What the loop streams.
pub(super) enum Pass {
    Agent(AgentEvent),
    /// Messages the user sent during the run, oldest first, now in the
    /// conversation before the model's next request.
    Steered(Vec<Taken>),
    /// Background sub-agent results added to the conversation before the
    /// model's next request.
    AgentsFinished,
    /// Background sub-agents are still working while the turn waits for them.
    Heartbeat,
    /// The agent summarizes older messages now, before it goes on; nothing
    /// streams until it is done.
    Compacting,
    /// The conversation as it stands at a pause, to save before the run goes
    /// on: after a model response is recorded, before its tools run, and
    /// after a tool round.
    Checkpoint(Snapshot),
}

/// A message the user sent during the run, as the conversation took it.
pub(super) struct Taken {
    pub(super) text: String,
    /// Its entry's time, which no other message shares.
    pub(super) at: DateTime<Utc>,
    pub(super) images: Vec<String>,
    pub(super) files: Vec<Upload>,
    pub(super) mentions: Vec<Mention>,
    pub(super) describing: Option<Describing>,
}

/// What a turn has added to the conversation at a pause.
pub(super) struct Snapshot {
    /// The run compacted the conversation, so `entries` are all of it
    /// rather than the entries since the turn began.
    pub(super) whole: bool,
    pub(super) entries: Vec<ConversationEntry>,
}

impl Snapshot {
    fn of(conversation: &Conversation, since: DateTime<Utc>, whole: bool) -> Self {
        let entries = conversation
            .entries()
            .iter()
            .filter(|entry| whole || entry.timestamp >= since)
            .cloned()
            .collect();
        Self { whole, entries }
    }
}

/// How flashmind's error recovery says it summarizes the conversation.
const RECOVERY_COMPACTING: &str = "Context limit reached; summarizing";

/// Tells, at a pause, whether the agent's next step compacts the
/// conversation, from what flashmind decides it on.
#[derive(Default)]
pub(super) struct CompactionWatch {
    /// The last model request's size.
    usage: Option<TurnUsage>,
    /// The conversation's length when the running tool calls started.
    tools_from: Option<usize>,
}

impl CompactionWatch {
    /// Notes what the model request used.
    pub(super) fn event(&mut self, event: &AgentEvent) {
        if let AgentEvent::Usage(usage) = event {
            self.usage = Some(TurnUsage {
                prompt_tokens: usage.prompt_tokens,
                completion_tokens: usage.completion_tokens,
                cache_read_tokens: usage.cache_read_tokens,
                cache_creation_tokens: usage.cache_creation_tokens,
            });
        }
    }

    /// Tool calls start; their results go after `len` entries.
    pub(super) fn tools(&mut self, len: usize) {
        self.tools_from = Some(len);
    }

    /// Whether the step after `checkpoint` compacts: after a tool round that
    /// grew the context past the trigger, or after a final reply whose
    /// request already passed it.
    pub(super) fn due(
        &mut self,
        checkpoint: Checkpoint,
        agent: &Agent,
        conversation: &Conversation,
    ) -> bool {
        let Some(usage) = &self.usage else {
            return false;
        };

        match checkpoint {
            Checkpoint::Tools => {
                let from = self
                    .tools_from
                    .take()
                    .unwrap_or(conversation.entries().len());
                let added = conversation.entries().get(from..).unwrap_or_default();
                agent.compaction_due_after_tools(usage, added).is_some()
            }
            Checkpoint::Assistant => {
                let ended = conversation.entries().last().is_some_and(|entry| {
                    matches!(&entry.kind, EntryKind::Assistant { tool_calls, .. }
                        if tool_calls.as_ref().is_none_or(Vec::is_empty))
                });
                ended
                    && agent.auto_compact()
                    && usage.prompt_tokens > agent.compaction_trigger_tokens()
            }
            Checkpoint::Compaction | Checkpoint::Recovery => false,
        }
    }
}

/// Whether `event` says error recovery starts summarizing the conversation.
pub(super) fn recovery_compacts(event: &AgentEvent) -> bool {
    matches!(event, AgentEvent::Status(status) if status.starts_with(RECOVERY_COMPACTING))
}

/// Runs the agent on `conversation` from `input`, like `Agent::start`, and
/// adds each message sent into `live` as a user message at the next pause.
/// At each checkpoint it streams the entries from `since` on. `reader` reads the
/// pictures and files of those messages; a run nobody sends any to has none.
pub(super) fn run<'a>(
    agent: &'a mut Agent,
    conversation: &'a mut Conversation,
    cancel: CancellationToken,
    input: AgentInput,
    live: &'a LiveRun,
    since: DateTime<Utc>,
    reader: Option<Reader<'a>>,
) -> impl Stream<Item = Pass> + 'a {
    run_with_agents(
        agent,
        conversation,
        cancel,
        input,
        live,
        since,
        reader,
        None,
    )
}

/// Like [`run`], also delivering finished background sub-agent summaries from
/// `agents` before model requests and waiting at [`RunBoundary::Settling`]
/// while background sub-agents remain active.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_with_agents<'a>(
    agent: &'a mut Agent,
    conversation: &'a mut Conversation,
    cancel: CancellationToken,
    input: AgentInput,
    live: &'a LiveRun,
    since: DateTime<Utc>,
    reader: Option<Reader<'a>>,
    agents: Option<&'a agents::Turn>,
) -> impl Stream<Item = Pass> + 'a {
    let cancel = cancel.child_token();

    async_stream::stream! {
        let _stop = cancel.clone().drop_guard();
        let mut run = AgentRun::new(conversation, input, None);
        let mut watch = CompactionWatch::default();
        let mut compacted = false;
        // The prompt is saved before the first model call.
        yield Pass::Checkpoint(Snapshot::of(conversation, since, compacted));

        loop {
            let boundary = {
                let mut step = run.advance(agent, conversation, &cancel);
                while let Some(event) = step.next().await {
                    watch.event(&event);
                    compacted |= matches!(event, AgentEvent::Compacted(_));
                    let compacts = recovery_compacts(&event);
                    yield Pass::Agent(event);

                    if compacts {
                        yield Pass::Compacting;
                    }
                }
                step.take_result()
                    .unwrap_or_else(|| Err(anyhow!("Agent step ended without a result")))
            };

            match boundary {
                Ok(RunBoundary::BeforeModel) => {
                    tool_attachments::prune_tool_images(conversation);
                    let delivered = agents.is_some_and(|agents| agents.deliver(conversation));
                    if delivered {
                        yield Pass::AgentsFinished;
                    }

                    let steered = if let Some(taken) = take(live, conversation, reader.as_ref()).await {
                        yield Pass::Steered(taken);
                        true
                    } else {
                        false
                    };

                    if delivered || steered {
                        yield Pass::Checkpoint(Snapshot::of(conversation, since, compacted));
                    }
                }
                // The model would end here: a message sent meanwhile or a background
                // sub-agent finishing keeps the turn going.
                Ok(RunBoundary::Settling) => {
                    loop {
                        let delivered = agents.is_some_and(|agents| agents.deliver(conversation));
                        if delivered {
                            yield Pass::AgentsFinished;
                        }

                        let steered = if let Some(taken) = take(live, conversation, reader.as_ref()).await {
                            yield Pass::Steered(taken);
                            true
                        } else {
                            false
                        };

                        if delivered || steered {
                            yield Pass::Checkpoint(Snapshot::of(conversation, since, compacted));
                            run.continue_turn();
                            break;
                        }

                        let Some(agents) = agents.filter(|agents| !cancel.is_cancelled() && agents.has_active()) else {
                            break;
                        };

                        tokio::select! {
                            _ = cancel.cancelled() => break,
                            _ = live.wait_for_steer() => {}
                            _ = agents.wait_for_update() => {}
                            _ = tokio::time::sleep(agents::HEARTBEAT) => {
                                yield Pass::Heartbeat;
                            }
                        }
                    }
                }
                Ok(RunBoundary::Checkpoint(checkpoint)) => {
                    yield Pass::Checkpoint(Snapshot::of(conversation, since, compacted));

                    if watch.due(checkpoint, agent, conversation) {
                        yield Pass::Compacting;
                    }
                }
                Ok(RunBoundary::Tools(calls)) => {
                    watch.tools(conversation.entries().len());
                    let mut interrupted = false;

                    for batch in agent.tool_batches(&calls) {
                        let completed = {
                            let mut execution = agent.execute_tool_batch(&batch, &cancel);
                            while let Some(event) = execution.next().await {
                                yield Pass::Agent(event);
                            }
                            execution.take_result().unwrap_or_default()
                        };

                        for done in completed {
                            interrupted |= done.result.is_interrupt();
                            for event in done.finish(conversation) {
                                yield Pass::Agent(event);
                            }
                        }
                        tool_attachments::prune_tool_images(conversation);
                        // A batch's results are kept while the next one runs.
                        yield Pass::Checkpoint(Snapshot::of(conversation, since, compacted));

                        if interrupted || cancel.is_cancelled() {
                            break;
                        }
                    }

                    // A call stopped to ask the user: the turn ends here.
                    if interrupted && !cancel.is_cancelled() {
                        run.finish(conversation);
                        yield Pass::Agent(AgentEvent::Done(String::new()));
                        break;
                    }
                }
                Ok(RunBoundary::Done(content)) => {
                    yield Pass::Agent(AgentEvent::Done(content));
                    break;
                }
                Err(error) => {
                    if cancel.is_cancelled() {
                        conversation.add(ConversationEntry::assistant("User interrupted the task"));
                    }
                    run.finish(conversation);
                    yield Pass::Agent(AgentEvent::Error(error.to_string()));
                    break;
                }
            }
        }
    }
}

/// Adds the messages waiting in `live` to `conversation`, each as a user
/// message with its pictures and files, and tells their senders. `None` when
/// none wait. Stopped before it is done, the senders it has not told learn
/// that the run ended.
async fn take(
    live: &LiveRun,
    conversation: &mut Conversation,
    reader: Option<&Reader<'_>>,
) -> Option<Vec<Taken>> {
    let steers = live.take_steers();

    if steers.is_empty() {
        return None;
    }

    let mut taken: Vec<Taken> = Vec::with_capacity(steers.len());

    for mut steer in steers {
        let message = mem::take(&mut steer.message);
        let mut reading = match reader {
            Some(reader) => {
                reader
                    .read(&message.text, &message.images, &message.files)
                    .await
            }
            None => Reading::default(),
        };

        if let Some(reader) = reader {
            let picked =
                mentions::read(reader.app, reader.user, reader.chat, &message.mentions).await;
            reading.parts.extend(picked);
        }

        let mut entry = ConversationEntry::user_with_parts(message.text.clone(), reading.parts);

        // The chat tells its messages apart by the millisecond.
        if let Some(last) = taken.last() {
            entry.timestamp = entry.timestamp.max(last.at + TimeDelta::milliseconds(1));
        }

        taken.push(Taken {
            text: message.text,
            at: entry.timestamp,
            images: message.images,
            files: message.files,
            mentions: message.mentions,
            describing: reading.describing,
        });
        conversation.add(entry);
        steer.taken();
    }

    Some(taken)
}
