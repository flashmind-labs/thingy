//! A turn's model loop that takes the messages the user sends while it runs.
//!
//! It is flashmind's own loop (`Agent::start`), driven step by step so the
//! messages go in where the run pauses before a model request: after the
//! tool calls running now finish, or when the model would end the turn.

use crate::agent::live::LiveRun;
use anyhow::anyhow;
use flashmind::{
    core::{Agent, AgentRun, CancellationToken, Conversation, ConversationEntry, RunBoundary},
    types::{AgentEvent, AgentInput},
};
use futures::Stream;

/// What the loop streams.
pub(super) enum Pass {
    Agent(AgentEvent),
    /// Messages the user sent during the run, oldest first, now in the
    /// conversation before the model's next request.
    Steered(Vec<String>),
}

/// Runs the agent on `conversation` from `input`, like `Agent::start`, and
/// adds each message sent into `live` as a user message at the next pause.
pub(super) fn run<'a>(
    agent: &'a mut Agent,
    conversation: &'a mut Conversation,
    cancel: CancellationToken,
    input: AgentInput,
    live: &'a LiveRun,
) -> impl Stream<Item = Pass> + 'a {
    let cancel = cancel.child_token();

    async_stream::stream! {
        let _stop = cancel.clone().drop_guard();
        let mut run = AgentRun::new(conversation, input, None);

        loop {
            let boundary = {
                let mut step = run.advance(agent, conversation, &cancel);
                while let Some(event) = step.next().await {
                    yield Pass::Agent(event);
                }
                step.take_result()
                    .unwrap_or_else(|| Err(anyhow!("Agent step ended without a result")))
            };

            match boundary {
                Ok(RunBoundary::BeforeModel) => {
                    if let Some(taken) = take(live, conversation) {
                        yield Pass::Steered(taken);
                    }
                }
                // The model would end here: a message sent meanwhile keeps the turn going.
                Ok(RunBoundary::Settling) => {
                    if let Some(taken) = take(live, conversation) {
                        run.continue_turn();
                        yield Pass::Steered(taken);
                    }
                }
                Ok(RunBoundary::Checkpoint(_)) => {}
                Ok(RunBoundary::Tools(calls)) => {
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
/// message, and tells their senders. `None` when none wait.
fn take(live: &LiveRun, conversation: &mut Conversation) -> Option<Vec<String>> {
    let steers = live.take_steers();

    if steers.is_empty() {
        return None;
    }

    let mut taken = Vec::with_capacity(steers.len());

    for steer in steers {
        conversation.add(ConversationEntry::user(steer.message.clone()));
        taken.push(steer.message.clone());
        steer.taken();
    }

    Some(taken)
}

#[cfg(test)]
#[path = "../../tests/app_run_steer.rs"]
mod tests;
