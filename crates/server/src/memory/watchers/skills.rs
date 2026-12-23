//! The skills watcher: `crate::memory::skills`'s review, run on a finished conversation.

use super::{
    WatcherKind, gate,
    runner::{Review, Watcher},
};
use crate::{memory::skills, protocol::AgentName, store::StoredMessage};
use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};

pub(crate) struct SkillsWatcher;

#[async_trait]
impl Watcher for SkillsWatcher {
    fn kind(&self) -> WatcherKind {
        WatcherKind::Skills
    }

    /// Only a stretch where Thingy did real work can hold steps worth keeping.
    fn worth_reading(&self, messages: &[StoredMessage], _kept: Option<DateTime<Utc>>) -> bool {
        gate::busy(messages)
    }

    async fn review(&self, review: &Review<'_>) -> Result<()> {
        // Steps the user repeats come from what they ask.
        if !review.transcript.talk {
            return Ok(());
        }

        let user = review.user;
        let done = skills::review(
            &review.app.store,
            review.generator,
            &user.skill_owner(),
            &review.transcript.text,
        )
        .await?;

        done.note(user, AgentName::SkillWatcher, review.chat).await;

        if !done.created.is_empty() || !done.updated.is_empty() {
            log::info!(
                "skills watcher: created {:?}, updated {:?}; user={user} chat={}",
                done.created,
                done.updated,
                review.chat
            );
        }

        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/memory_watchers_skills.rs"]
mod tests;
