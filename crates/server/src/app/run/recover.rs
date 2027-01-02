//! Keeps a running turn's steps as they happen, so a server that dies
//! mid-turn leaves the prompt and the finished steps behind, and saves the
//! turns it left running as cut off when the next server starts.

use super::{keep_stopped, steer::Snapshot};
use crate::{
    account::user::User,
    agent::{
        steps::{self, CallNotes, TurnsByTime},
        tool_attachments,
    },
    app::{App, agents},
    protocol::Run,
    store::{
        FinishedTurn, RunCheckpoint, RunStatus, StepBody, Stranded, SubagentCheckpoint, TurnRecord,
    },
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use flashmind::{
    core::{Conversation, ConversationEntry, EntryKind},
    types::{ContentPart, ReasoningLevel},
};
use std::{sync::Arc, time::Duration};
use tokio::time::{Instant, timeout};
use uuid::Uuid;

/// How long a checkpoint may hold up the turn; one that fails is skipped.
const SAVE_WAIT: Duration = Duration::from_secs(5);

/// The least time between two saves that only agents' steps ask for.
const AGENT_SAVE_GAP: Duration = Duration::from_millis(1500);

/// Saves a turn's checkpoints as it reaches them.
pub(super) struct Checkpoints {
    started: DateTime<Utc>,
    model: String,
    thinking: Option<ReasoningLevel>,
    /// The turn's latest checkpoint, saved again when only its agents moved.
    latest: Option<RunCheckpoint>,
    /// The last checkpoint saved, so an unchanged one is not written again.
    saved: String,
    saved_at: Instant,
    /// When to save the agents' steps not saved yet.
    due: Option<Instant>,
}

impl Checkpoints {
    pub(super) fn new(
        started: DateTime<Utc>,
        model: String,
        thinking: Option<ReasoningLevel>,
    ) -> Self {
        Self {
            started,
            model,
            thinking,
            latest: None,
            saved: String::new(),
            saved_at: Instant::now(),
            due: None,
        }
    }

    /// Saves `snapshot` and `subagents` over the last checkpoint. A failed save is logged
    /// and the turn goes on: the next checkpoint holds everything again.
    pub(super) async fn save(
        &mut self,
        user: &User,
        run: &Run,
        snapshot: Snapshot,
        subagents: Vec<SubagentCheckpoint>,
    ) {
        self.latest = Some(RunCheckpoint {
            started: self.started,
            model: self.model.clone(),
            whole: snapshot.whole,
            thinking: self.thinking,
            attachments_left_out: snapshot.entries.iter().any(|entry| {
                entry.timestamp >= self.started
                    && matches!(&entry.kind, EntryKind::User { parts: Some(_), .. })
            }),
            entries: kept(snapshot.entries),
            subagents: Vec::new(),
        });
        self.save_agents(user, run, subagents).await;
    }

    /// Notes that an agent took a step, which is saved at [`Self::due`].
    pub(super) fn agent_stepped(&mut self) {
        self.due
            .get_or_insert_with(|| Instant::now().max(self.saved_at + AGENT_SAVE_GAP));
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.due
    }

    /// Saves the latest checkpoint with the agents as they are now.
    pub(super) async fn save_agents(
        &mut self,
        user: &User,
        run: &Run,
        mut subagents: Vec<SubagentCheckpoint>,
    ) {
        self.due = None;
        let Some(checkpoint) = &mut self.latest else {
            return;
        };

        keep_entries(&mut subagents);
        checkpoint.subagents = subagents;
        let raw = match serde_json::to_string(checkpoint) {
            Ok(raw) => raw,
            Err(error) => {
                log::warn!("unable to write a checkpoint: {error}; run_id={}", run.id);
                return;
            }
        };

        if raw == self.saved {
            return;
        }

        self.saved_at = Instant::now();

        match timeout(SAVE_WAIT, user.save_checkpoint(run, &raw)).await {
            Ok(Ok(())) => self.saved = raw,
            Ok(Err(error)) => {
                log::warn!("unable to save a checkpoint: {error:#}; run_id={}", run.id)
            }
            Err(_) => log::warn!("saving a checkpoint timed out; run_id={}", run.id),
        }
    }
}

/// Keeps each agent's conversation as [`kept`] keeps the chat's.
pub(super) fn keep_entries(subagents: &mut [SubagentCheckpoint]) {
    for agent in subagents {
        agent.entries = kept(std::mem::take(&mut agent.entries));
    }
}

/// `entries` as the chat keeps them: without recalled memories, the files
/// tools showed the model, or the pictures sent with a prompt, which the
/// turn saves once it ends.
fn kept(entries: Vec<ConversationEntry>) -> Vec<ConversationEntry> {
    let mut kept = Conversation::new();

    for mut entry in entries.into_iter().filter(|entry| !entry.is_memory()) {
        if let EntryKind::User { content, parts } = &mut entry.kind {
            *parts = lost_parts(content);
        }

        kept.add(entry);
    }

    tool_attachments::drop_attachments(&mut kept);
    kept.entries().to_vec()
}

/// What stands for the lost pictures and files of a prompt that says `text`:
/// something only when it has no words, as models refuse an empty message.
fn lost_parts(text: &str) -> Option<Vec<ContentPart>> {
    text.trim().is_empty().then(|| {
        vec![ContentPart::Text {
            text: "[Pictures or files, lost in a server restart.]".to_owned(),
        }]
    })
}

/// Marks `run`, saved as cut off by a restart, to be picked up on the next
/// start, unless it was picked up too often in a row; `reset` starts that
/// count over. A failure is logged: the turn stays cut off.
pub(super) async fn mark(user: &User, run: &Run, reset: bool) {
    match user.mark_cut_off(run, reset).await {
        Ok(true) => {}
        Ok(false) => log::warn!(
            "a cut off run was picked up too often in a row, not again; run_id={}",
            run.id
        ),
        Err(error) => log::warn!(
            "unable to mark the run to pick up: {error:#}; run_id={}",
            run.id
        ),
    }
}

/// What a turn picked up after a crash is told about what its messages came with.
const ATTACHMENTS_LOST: &str = "The pictures, files or page that came with the user's last \
                                messages were lost in the server restart. If you need one, read \
                                the page again or ask the user to send it again.";

impl App {
    /// Saves the turns the last server left running as cut off by a restart,
    /// with the prompt and the steps they had saved, then ends any run left.
    /// Called once on start, before the apps connect. The chat turns are then
    /// picked up with `resume_cut_off`.
    pub async fn recover(self: &Arc<Self>) -> Result<()> {
        for stranded in self.store.stranded().await? {
            if let Err(error) = self.save_stranded(&stranded).await {
                log::warn!(
                    "unable to save a turn the last server left running: {error:#}; run_id={}",
                    stranded.run.id
                );
            }
        }

        self.store.recover().await
    }

    async fn save_stranded(self: &Arc<Self>, stranded: &Stranded) -> Result<()> {
        let Some(account) = self.store.account(&stranded.user).await? else {
            return Ok(());
        };
        let user = self.unstarted_user(&account).await?;
        let chat = Uuid::parse_str(&stranded.run.session_id)?;
        let mut context = user
            .context(chat)
            .await?
            .map_or_else(Conversation::new, |context| context.conversation);
        let mut thinking = None;
        let (started, model) = match (&stranded.checkpoint, &stranded.prompt) {
            (Some(checkpoint), _) => {
                if checkpoint.whole {
                    context = Conversation::new();
                }

                for entry in &checkpoint.entries {
                    context.add(entry.clone());
                }

                thinking = checkpoint.thinking;
                (checkpoint.started, checkpoint.model.clone())
            }
            // It died before its first checkpoint: the prompt is the turn,
            // at the time the chat shows it.
            (None, Some((prompt, sent_at))) => {
                let mut asked = ConversationEntry::user_with_parts(
                    prompt.clone(),
                    lost_parts(prompt).unwrap_or_default(),
                );
                asked.timestamp = *sent_at;
                context.add(asked);
                (*sent_at, String::new())
            }
            // An answer to a card, or a pick-up. The calls the answer allowed
            // may have run, so they are closed below as cut off: left open,
            // the card would run them again.
            (None, None) if stranded.chat_turn => (Utc::now(), String::new()),
            (None, None) => return Ok(()),
        };

        let subagents = match &stranded.checkpoint {
            Some(checkpoint) => {
                if !checkpoint.subagents.is_empty()
                    && let Err(error) = user
                        .save_subagents(&stranded.run, &checkpoint.subagents)
                        .await
                {
                    log::warn!(
                        "unable to keep agents: {error:#}; run_id={}",
                        stranded.run.id
                    );
                }

                checkpoint.subagents.clone()
            }
            // A pick-up that died before its first checkpoint still has the agents it was to
            // resume.
            None if stranded.chat_turn && stranded.prompt.is_none() => user
                .claim_subagents(&stranded.run)
                .await
                .unwrap_or_else(|error| {
                    log::warn!(
                        "unable to read agents: {error:#}; run_id={}",
                        stranded.run.id
                    );
                    Vec::new()
                }),
            None => Vec::new(),
        };
        let notices = agents::hand_over(&mut context, &subagents);
        let failed = keep_stopped(&mut context, String::new(), String::new(), true);

        for notice in notices {
            context.add(notice);
        }

        if stranded
            .checkpoint
            .as_ref()
            .is_some_and(|checkpoint| checkpoint.attachments_left_out)
        {
            context.add(ConversationEntry::system_message(ATTACHMENTS_LOST));
        }

        let mut turns = TurnsByTime::new();

        if let Some(asked) = context
            .entries()
            .iter()
            .find(|entry| entry.timestamp >= started && entry.is_user())
        {
            turns.insert(
                asked.timestamp.timestamp_millis(),
                TurnRecord {
                    model,
                    auto_thinking: thinking,
                    ..TurnRecord::default()
                },
            );
        }

        let calls = CallNotes {
            failed: failed.into_iter().collect(),
            descriptions: Default::default(),
            scripted: Default::default(),
            models: Default::default(),
        };
        let mut saved = steps::steps(context.entries(), Some(started), &calls, &turns);

        for step in &mut saved.steps {
            if let StepBody::Tool {
                call_id, output, ..
            } = &mut step.body
                && let Some(shown) = subagents
                    .iter()
                    .find(|agent| agent.call_id == *call_id)
                    .and_then(agents::shown_saved)
            {
                *output = shown;
            }
        }

        let turn = FinishedTurn {
            memories: &[],
            context: &context,
            prompt_tokens: None,
            steps: &saved.steps,
            bump: true,
            carried: TurnRecord {
                reasoning: saved.carried_reasoning.clone(),
                ..TurnRecord::default()
            },
            thoughts: &saved.thoughts,
        };
        user.finish(&stranded.run, Some(turn), RunStatus::Interrupted)
            .await?;

        // A finished agent's card can sit in an earlier turn, one it was resumed from.
        for agent in subagents.iter().filter(|agent| agent.finished.is_some()) {
            let Some(shown) = agents::shown_saved(agent) else {
                continue;
            };
            let success = matches!(agent.finished, Some(Ok(_)));

            if let Err(error) = self
                .store
                .update_tool_result(chat, &agent.call_id, &shown, success)
                .await
            {
                log::warn!(
                    "unable to update an agent's card: {error:#}; run_id={}",
                    stranded.run.id
                );
            }
        }

        if stranded.chat_turn {
            // It may be what took the server down, so it always counts.
            mark(&user, &stranded.run, false).await;
        }

        log::info!(
            "saved a turn the last server left running; run_id={}",
            stranded.run.id
        );
        Ok(())
    }
}
