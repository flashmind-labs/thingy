//! The user's runs.

use super::User;
use crate::{
    protocol::{ChatPick, Run},
    store::{CreateRun, Others, Separator},
};
use anyhow::Result;
use uuid::Uuid;

impl User {
    /// Starts a run for `message` in `session`; a repeated `request` returns its existing run.
    pub async fn create_run(
        &self,
        session: Uuid,
        request: &str,
        message: &str,
    ) -> Result<CreateRun> {
        self.store
            .create_run(&self.key, session, request, message)
            .await
    }

    /// Starts a run for `message` in `session`, attaching `bot_id` to a new or unassigned chat.
    pub async fn create_run_for_bot(
        &self,
        session: Uuid,
        request: &str,
        message: &str,
        bot_id: Option<&str>,
    ) -> Result<CreateRun> {
        self.store
            .create_run_for_bot(&self.key, session, request, message, bot_id)
            .await
    }

    /// Starts a run an event woke in `chat`.
    pub async fn create_event_run_for_bot(
        &self,
        session: Uuid,
        request: &str,
        message: &str,
        bot_id: Option<&str>,
    ) -> Result<CreateRun> {
        self.store
            .create_event_run_for_bot(&self.key, session, request, message, bot_id)
            .await
    }

    /// Starts a prompt run in `session`, attaching `bot_id` to a new or unassigned chat,
    /// and shows the prompt on every device at once. A chat it begins keeps `pick`.
    pub async fn create_prompt_run_for_bot(
        &self,
        session: Uuid,
        request: &str,
        message: &str,
        bot_id: Option<&str>,
        pick: &ChatPick,
    ) -> Result<CreateRun> {
        let created = self
            .store
            .create_prompt_run_for_bot(&self.key, session, request, message, bot_id, pick)
            .await?;

        if let CreateRun::Created(run) = &created {
            self.changed(&run.session_id);
        }

        Ok(created)
    }

    /// Starts a routine run in `session`, showing its separator on every device at once.
    pub async fn create_scheduled_run_for_bot(
        &self,
        session: Uuid,
        request: &str,
        message: &str,
        separator: Separator<'_>,
        bot_id: Option<&str>,
    ) -> Result<CreateRun> {
        let created = self
            .store
            .create_scheduled_run_for_bot(&self.key, session, request, message, separator, bot_id)
            .await?;

        if let CreateRun::Created(run) = &created {
            self.changed(&run.session_id);
        }

        Ok(created)
    }

    /// Whether the reply of `run`, which starts now in `chat`, can hold text of `kind`.
    pub(crate) async fn can_repeat(&self, run: &Run, chat: Uuid, kind: Others) -> Result<bool> {
        self.store.can_repeat(&self.key, run, chat, kind).await
    }

    /// Saves what running `run` has added to its chat so far.
    pub(crate) async fn save_checkpoint(&self, run: &Run, checkpoint: &str) -> Result<()> {
        self.store.save_checkpoint(&self.key, run, checkpoint).await
    }

    /// Marks `run`, cut off by a restart with its turn saved, to be picked up on the next start,
    /// if it may be. `reset` starts its count of pickups in a row over.
    pub(crate) async fn mark_cut_off(&self, run: &Run, reset: bool) -> Result<bool> {
        self.store.mark_cut_off(&self.key, run, reset).await
    }

    /// The run going on in `session`, if any.
    pub async fn active_run(&self, session: Uuid) -> Result<Option<Run>> {
        self.store.active_run(&self.key, session).await
    }

    /// The runs going on in any of the user's sessions.
    pub async fn active_runs(&self) -> Result<Vec<Run>> {
        self.store.active_runs(&self.key).await
    }

    /// The run already started for `request`, without starting one.
    pub async fn existing_run(
        &self,
        session: Uuid,
        request: &str,
        message: &str,
    ) -> Result<Option<CreateRun>> {
        self.store
            .run_for_request(self.key.as_ref(), session, request, Some(message))
            .await
    }

    /// The run already started for `request` in `session`, whatever its message.
    pub(crate) async fn run_for_spoken(
        &self,
        session: Uuid,
        request: &str,
    ) -> Result<Option<CreateRun>> {
        self.store
            .run_for_request(self.key.as_ref(), session, request, None)
            .await
    }

    /// The run with `id`, if it is the user's.
    pub async fn run(&self, id: &str) -> Result<Option<Run>> {
        self.store.run(&self.key, id).await
    }
}
