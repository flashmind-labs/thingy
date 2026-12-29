//! Turn kind selection (chat vs voice) and carrying a resumed turn's model and thinking.

use super::{App, TurnKind};
use crate::{account::user::User, routines::history, store::TurnRecord};
use flashmind::types::{Model, ReasoningLevel};
use uuid::Uuid;

/// The model and thinking override a resumed turn carries on with.
pub(super) struct ResumedTurn {
    pub model: Model,
    pub thinking: Option<ReasoningLevel>,
}

impl App {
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
            &self.model_for(user.id(), TurnKind::Voice),
            spoken_prompt,
            resumed_on.as_deref(),
        )
    }

    /// The model `session` last ran on, when the user has a conversation there. `None` for a
    /// routine's own chat, and for one that last ran on the voice model.
    pub(super) async fn conversation_model(
        &self,
        user: &User,
        session: Uuid,
    ) -> anyhow::Result<Option<Model>> {
        let talks = user
            .context(session)
            .await?
            .is_some_and(|context| history::has_conversation(&context.conversation));

        if !talks {
            return Ok(None);
        }

        let model = self
            .resumed_turn(user, session)
            .await
            .map(|turn| turn.model);
        Ok(model.filter(|model| *model != self.model_for(user.id(), TurnKind::Voice)))
    }

    /// The model and thinking override for the turn a resumed session stopped in,
    /// so it finishes on the same model it began on.
    pub(super) async fn resumed_turn(&self, user: &User, session: Uuid) -> Option<ResumedTurn> {
        let turn = last_turn(user, session).await?;
        let model = self
            .models
            .find(&turn.model)
            .cloned()
            .or_else(|| turn.model.parse::<Model>().ok())?;
        Some(ResumedTurn {
            model,
            thinking: turn.auto_thinking,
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
