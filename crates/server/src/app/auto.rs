//! Auto: Jev picks the thinking of each prompt on the server's model, whenever the config
//! names `auto_models`. A user's own Auto switch from older apps is ignored.

use super::{App, TurnKind, learning::earlier_turns};
use crate::{
    account::user::User, agent::models::AutoModel, memory::memories::clip, store::TurnRecord,
};
use chrono::Utc;
use flashmind::{
    core::Conversation,
    types::{Model, ReasoningLevel},
};
use std::{fmt::Write, slice};
use tokio::time::Instant;
use uuid::Uuid;

/// Characters of the prompt Jev reads.
const MAX_PROMPT_CHARS: usize = 4_000;

/// What Jev picked for a turn.
pub(super) struct AutoChoice {
    pub model: Model,
    pub thinking: ReasoningLevel,
}

/// The prompt Jev routes, with what came before it.
pub(super) struct Prompt<'a> {
    pub message: &'a str,
    pub images: usize,
    pub conversation: &'a Conversation,
}

impl App {
    /// Jev's thinking pick for `prompt`; `None` when Auto is unavailable or Jev fails.
    pub(super) async fn auto_pick(&self, user: &User, prompt: &Prompt<'_>) -> Option<AutoChoice> {
        let decision = self.decision()?;

        if self.models.auto().is_empty() {
            return None;
        }

        let model = self.model_for(TurnKind::Chat);
        let own = AutoModel {
            name: model.name().to_owned(),
            model,
            when: String::new(),
        };
        let started = Instant::now();

        match decision.route(&state(prompt), slice::from_ref(&own)).await {
            Ok(routed) => {
                log::info!(
                    "auto picked; user={} model={} thinking={} ms={}",
                    user.id(),
                    routed.model.model,
                    routed.thinking,
                    started.elapsed().as_millis()
                );
                Some(AutoChoice {
                    model: routed.model.model.clone(),
                    thinking: routed.thinking,
                })
            }
            Err(error) => {
                log::warn!("auto pick failed; user={}: {error:#}", user.id());
                None
            }
        }
    }

    /// What kind of turn this is for its model: a spoken prompt, or a turn
    /// resuming one that ran on the voice model, is a voice turn, so a voice
    /// reply ends as fast as it began.
    pub(super) async fn turn_kind(
        &self,
        user: &User,
        session: Uuid,
        spoken_prompt: bool,
        resumed: bool,
    ) -> TurnKind {
        let resumed_on = match resumed {
            true => last_turn(user, session).await.map(|turn| turn.model),
            false => None,
        };
        turn_kind(
            &self.model_for(TurnKind::Voice),
            spoken_prompt,
            resumed_on.as_deref(),
        )
    }

    /// Jev's pick for the turn a resumed session stopped in, so it ends on the same model.
    pub(super) async fn resumed_pick(&self, user: &User, session: Uuid) -> Option<AutoChoice> {
        let turn = last_turn(user, session).await?;
        Some(AutoChoice {
            thinking: turn.auto_thinking?,
            model: self.models.find(&turn.model)?.clone(),
        })
    }
}

/// A voice turn for a spoken prompt, or for a turn resuming one that last
/// ran on the voice model `model`; a chat turn otherwise.
pub(super) fn turn_kind(model: &Model, spoken_prompt: bool, resumed_on: Option<&str>) -> TurnKind {
    let resumes_voice = resumed_on.is_some_and(|on| on == model.to_string());

    if spoken_prompt || resumes_voice {
        TurnKind::Voice
    } else {
        TurnKind::Chat
    }
}

/// What the newest turn of `session` ran with, when it is known.
async fn last_turn(user: &User, session: Uuid) -> Option<TurnRecord> {
    user.last_turn(session)
        .await
        .inspect_err(|error| log::warn!("reading the last turn failed: {error:#}"))
        .ok()
        .flatten()
}

/// The latest message and the turn before it, as Jev reads them.
fn state(prompt: &Prompt<'_>) -> String {
    let mut state = String::new();

    if let Some(turn) = earlier_turns(prompt.conversation, Utc::now()).pop() {
        let _ = write!(state, "Earlier turn:\n{turn}\n\n");
    }

    state.push_str("Latest message from the user: ");
    state.push_str(&clip(prompt.message, MAX_PROMPT_CHARS));

    if prompt.images > 0 {
        let _ = write!(state, "\n({} image(s) attached)", prompt.images);
    }

    state
}

#[cfg(test)]
#[path = "../tests/app_auto.rs"]
mod tests;
