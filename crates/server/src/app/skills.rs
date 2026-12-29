//! When to review a chat for skills, and what the review reads.

use super::{App, TurnKind};
use crate::{
    account::user::User,
    agent::{metering::as_agent, shared_chat::learning_note},
    memory::skills::{self, REVIEW_TOOL_CALLS, REVIEW_TURNS},
    protocol::AgentName,
    store::Review,
};
use chrono::Utc;
use std::sync::Arc;
use uuid::Uuid;

impl App {
    /// Counts a finished turn and, when due or `corrected`, reviews turns since the last review.
    pub(super) fn count_for_skills(
        self: &Arc<Self>,
        user: &Arc<User>,
        chat: Uuid,
        tool_calls: usize,
        corrected: bool,
    ) {
        // The skills watcher reads the whole chat once it is finished.
        if self
            .watchers
            .watches(crate::memory::watchers::WatcherKind::Skills)
        {
            return;
        }

        let app = self.clone();
        let user = user.clone();
        tokio::spawn(async move {
            let Some(review) = app.claim_review(chat, tool_calls, corrected).await else {
                return;
            };
            let context = match user.context(chat).await {
                Ok(Some(context)) => context.conversation,
                Ok(None) => return,
                Err(error) => {
                    log::warn!("skill review could not load the chat: {error:#}; user={user}");
                    return;
                }
            };
            let shared_from = match user.shared_from(chat).await {
                Ok(from) => from,
                Err(error) => {
                    log::warn!("skill review could not read who shared the chat: {error:#}");
                    return;
                }
            };
            let repeats_shared = app.newest_repeats_shared(&user, chat).await;
            let shared_note = learning_note(shared_from.as_deref(), repeats_shared);
            let transcript = skills::transcript(context.entries(), review.since);
            let llm = app.llm_for(user.id(), TurnKind::Chat);
            let generator = app.generator_on(user.id(), &llm);
            let owner = user.skill_owner();
            let reviewing = skills::review(
                &app.store,
                generator,
                &owner,
                &transcript,
                shared_note.as_deref(),
            );
            match as_agent(AgentName::SkillReview, reviewing).await {
                Ok(done) => {
                    done.note(&user, AgentName::SkillReview, chat).await;
                    log::info!(
                        "skill review: created {:?}, updated {:?}; user={user} chat={chat}",
                        done.created,
                        done.updated
                    );
                }
                Err(error) => log::warn!("skill review failed: {error:#}; user={user}"),
            }
        });
    }

    /// Counts a turn in `chat` and claims a due review, so two turns ending together don't both review.
    async fn claim_review(&self, chat: Uuid, tool_calls: usize, corrected: bool) -> Option<Review> {
        let counted = self.store.count_skill_turn(chat).await;
        let review = match counted {
            Ok(review) => review,
            Err(error) => {
                log::warn!("unable to count a turn for skills: {error:#}; chat={chat}");
                return None;
            }
        };

        if review.turns < REVIEW_TURNS && tool_calls < REVIEW_TOOL_CALLS && !corrected {
            return None;
        }

        if let Err(error) = self.store.reviewed_skills(chat, Utc::now()).await {
            log::warn!("unable to start a skill review: {error:#}; chat={chat}");
            return None;
        }

        Some(review)
    }
}
