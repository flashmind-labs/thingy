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
    app::App,
    protocol::Run,
    store::{FinishedTurn, RunCheckpoint, RunStatus, Stranded, TurnRecord},
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use flashmind::core::{Conversation, ConversationEntry, EntryKind};
use std::{sync::Arc, time::Duration};
use tokio::time::timeout;
use uuid::Uuid;

/// How long a checkpoint may hold up the turn; one that fails is skipped.
const SAVE_WAIT: Duration = Duration::from_secs(5);

/// Saves a turn's checkpoints as it reaches them.
pub(super) struct Checkpoints {
    started: DateTime<Utc>,
    model: String,
    /// The last checkpoint saved, so an unchanged one is not written again.
    last: String,
}

impl Checkpoints {
    pub(super) fn new(started: DateTime<Utc>, model: String) -> Self {
        Self {
            started,
            model,
            last: String::new(),
        }
    }

    /// Saves `snapshot` over the last checkpoint. A failed save is logged and
    /// the turn goes on: the next checkpoint holds everything again.
    pub(super) async fn save(&mut self, user: &User, run: &Run, snapshot: Snapshot) {
        let checkpoint = RunCheckpoint {
            started: self.started,
            model: self.model.clone(),
            whole: snapshot.whole,
            entries: kept(snapshot.entries),
        };
        let raw = match serde_json::to_string(&checkpoint) {
            Ok(raw) => raw,
            Err(error) => {
                log::warn!("unable to write a checkpoint: {error}; run_id={}", run.id);
                return;
            }
        };

        if raw == self.last {
            return;
        }

        match timeout(SAVE_WAIT, user.save_checkpoint(run, &raw)).await {
            Ok(Ok(())) => self.last = raw,
            Ok(Err(error)) => {
                log::warn!("unable to save a checkpoint: {error:#}; run_id={}", run.id)
            }
            Err(_) => log::warn!("saving a checkpoint timed out; run_id={}", run.id),
        }
    }
}

/// `entries` as the chat keeps them: without recalled memories, the files
/// tools showed the model, or the pictures sent with a prompt, which the
/// turn saves once it ends.
fn kept(entries: Vec<ConversationEntry>) -> Vec<ConversationEntry> {
    let mut kept = Conversation::new();

    for mut entry in entries.into_iter().filter(|entry| !entry.is_memory()) {
        if let EntryKind::User { parts, .. } = &mut entry.kind {
            *parts = None;
        }

        kept.add(entry);
    }

    tool_attachments::drop_attachments(&mut kept);
    kept.entries().to_vec()
}

impl App {
    /// Saves the turns the last server left running as cut off by a restart,
    /// with the prompt and the steps they had saved, then ends any run left.
    /// Called once on start, before the apps connect. They are not picked up
    /// on their own: a call may have run that no checkpoint recorded.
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
        let user = self.user_for(&account);
        let chat = Uuid::parse_str(&stranded.run.session_id)?;
        let mut context = user
            .context(chat)
            .await?
            .map_or_else(Conversation::new, |context| context.conversation);
        let (started, model) = match (&stranded.checkpoint, &stranded.prompt) {
            (Some(checkpoint), _) => {
                if checkpoint.whole {
                    context = Conversation::new();
                }

                for entry in &checkpoint.entries {
                    context.add(entry.clone());
                }

                (checkpoint.started, checkpoint.model.clone())
            }
            // It died before its first checkpoint: the prompt is the turn,
            // at the time the chat shows it.
            (None, Some((prompt, sent_at))) => {
                let mut asked = ConversationEntry::user(prompt.clone());
                asked.timestamp = *sent_at;
                context.add(asked);
                (*sent_at, String::new())
            }
            (None, None) => return Ok(()),
        };

        let failed = keep_stopped(&mut context, String::new(), String::new(), true);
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
                    ..TurnRecord::default()
                },
            );
        }

        let calls = CallNotes {
            failed: failed.into_iter().collect(),
            descriptions: Default::default(),
        };
        let saved = steps::steps(context.entries(), Some(started), &calls, &turns);
        let turn = FinishedTurn {
            context: &context,
            prompt_tokens: None,
            steps: &saved.steps,
            stands_alone: false,
            bump: true,
            carried: TurnRecord {
                reasoning: saved.carried_reasoning.clone(),
                ..TurnRecord::default()
            },
            thoughts: &saved.thoughts,
        };
        user.finish(&stranded.run, Some(turn), RunStatus::Interrupted)
            .await?;
        log::info!(
            "saved a turn the last server left running; run_id={}",
            stranded.run.id
        );
        Ok(())
    }
}
