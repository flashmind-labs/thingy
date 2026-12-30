//! The user's cron routines and the grants they hold.

use super::User;
use crate::{
    protocol::Cron,
    routines::{
        source_check::{CheckState, SourceCheck},
        waits::WaitFor,
    },
    store::{CronRun, GrantRow, NewGrant, RoutineUpdate, RoutineWait},
};
use anyhow::Result;
use flashmind::cron::CronJob;
use uuid::Uuid;

impl User {
    /// The user's scheduled jobs, newest first.
    pub async fn list_crons(&self) -> Result<Vec<Cron>> {
        self.store.list_crons(&self.key).await
    }

    /// Schedules a repeating job and returns its id.
    pub async fn create_cron(&self, label: &str, schedule: &str, prompt: &str) -> Result<String> {
        self.store
            .create_cron(&self.key, label, schedule, prompt)
            .await
    }

    /// Schedules a repeating job that replies in `chat` and returns its id.
    pub(crate) async fn create_cron_in_chat(
        &self,
        label: &str,
        schedule: &str,
        prompt: &str,
        chat: Uuid,
    ) -> Result<String> {
        self.store
            .create_cron_in_chat(&self.key, label, schedule, prompt, chat)
            .await
    }

    /// Schedules a repeating job optionally bound to a bot and returns its id.
    pub async fn create_cron_for_bot(
        &self,
        label: &str,
        schedule: &str,
        prompt: &str,
        bot_id: Option<&str>,
        thread: Option<crate::protocol::RoutineThread>,
    ) -> Result<String> {
        self.store
            .create_cron_for_bot(&self.key, label, schedule, prompt, bot_id, thread)
            .await
    }

    /// Changes a job, optionally updating or clearing its assigned bot; `false` when the user has no such job.
    pub async fn update_cron_with_bot(
        &self,
        id: &str,
        enabled: Option<bool>,
        label: Option<&str>,
        schedule: Option<&str>,
        bot: Option<Option<&str>>,
        thread: Option<crate::protocol::RoutineThread>,
    ) -> Result<bool> {
        self.store
            .update_cron_with_bot(
                &self.key,
                id,
                RoutineUpdate {
                    enabled,
                    label,
                    schedule,
                    bot,
                    thread,
                },
            )
            .await
    }

    /// Flips whether a job is enabled and returns the new state, or `None` when the user has no such job.
    pub async fn toggle_cron(&self, id: &str) -> Result<Option<bool>> {
        self.store.toggle_cron(&self.key, id).await
    }

    /// One of the user's jobs as the scheduler sees it.
    pub async fn cron_job(&self, id: Uuid) -> Result<Option<CronJob>> {
        self.store.cron_job(id, Some(self.key.as_ref())).await
    }

    /// The read routine `id` makes before its agent starts, if it has one.
    pub(crate) async fn source_check(&self, id: Uuid) -> Result<Option<CheckState>> {
        self.store.source_check(&self.key, id).await
    }

    /// Sets or clears the read of routine `id`; false when the user has no such scheduled routine.
    pub(crate) async fn set_source_check(
        &self,
        id: Uuid,
        check: Option<&SourceCheck>,
    ) -> Result<bool> {
        self.store.set_source_check(&self.key, id, check).await
    }

    /// Whether the runs of routine `id` start without their chat's earlier messages.
    pub(crate) async fn starts_fresh(&self, id: &str) -> Result<bool> {
        self.store.starts_fresh(&self.key, id).await
    }

    /// Sets whether the runs of routine `id` start without their chat's earlier messages; false
    /// when the user has no such repeating routine.
    pub(crate) async fn set_starts_fresh(&self, id: Uuid, fresh: bool) -> Result<bool> {
        self.store.set_starts_fresh(&self.key, id, fresh).await
    }

    /// Keeps the hash of what routine `id` read for the run that just started.
    pub(crate) async fn source_seen(&self, id: Uuid, seen: &str) -> Result<()> {
        self.store.source_seen(&self.key, id, seen).await
    }

    /// Deletes a job; `false` when the user has no such job.
    pub async fn delete_cron(&self, id: &str) -> Result<bool> {
        self.store.delete_cron(&self.key, id).await
    }

    /// Opens a routine's dedicated chat, creating it if needed, and returns its id.
    pub async fn open_cron_chat(&self, id: &str) -> Result<Option<Uuid>> {
        self.store.open_cron_chat(&self.key, id).await
    }

    /// Records that a routine run started.
    pub(crate) async fn record_cron_run_start(&self, cron_id: &str, run_id: &str) -> Result<()> {
        self.store
            .record_cron_run_start(&self.key, cron_id, run_id)
            .await
    }

    /// Records how a routine run finished.
    pub(crate) async fn record_cron_run_finish(
        &self,
        run_id: &str,
        status: &str,
        notified: bool,
        note: &str,
    ) -> Result<()> {
        self.store
            .record_cron_run_finish(run_id, status, notified, note)
            .await
    }

    /// Up to `per_routine` most recent runs for each of the user's routines, newest first.
    pub(crate) async fn recent_cron_runs(&self, per_routine: i64) -> Result<Vec<CronRun>> {
        self.store.recent_cron_runs(&self.key, per_routine).await
    }

    /// Saves what a routine's run left to do until the user did `until`.
    pub(crate) async fn add_routine_wait(&self, until: WaitFor, wait: &RoutineWait) -> Result<()> {
        self.store.add_routine_wait(&self.key, until, wait).await
    }

    /// The routines with a run waiting for `until`.
    pub(crate) async fn waiting_routines(&self, until: WaitFor) -> Result<Vec<Uuid>> {
        self.store.waiting_routines(&self.key, until).await
    }

    /// What `routine` left to do until `until`, oldest first.
    pub(crate) async fn routine_waits(
        &self,
        until: WaitFor,
        routine: Uuid,
    ) -> Result<Vec<RoutineWait>> {
        self.store.routine_waits(&self.key, until, routine).await
    }

    pub(crate) async fn delete_routine_waits(&self, waits: &[RoutineWait]) -> Result<()> {
        self.store.delete_routine_waits(&self.key, waits).await
    }

    /// Saves a grant the user approved and returns its id.
    pub(crate) async fn create_grant(&self, grant: NewGrant<'_>) -> Result<Uuid> {
        self.store.create_grant(&self.key, grant).await
    }

    /// The user's grants in force, newest first.
    pub(crate) async fn live_grants(&self) -> Result<Vec<GrantRow>> {
        self.store.live_grants(&self.key).await
    }

    /// The grants in force for calls of `tool` in runs of `routine`.
    pub(crate) async fn routine_grants(&self, routine: Uuid, tool: &str) -> Result<Vec<GrantRow>> {
        self.store.routine_grants(&self.key, routine, tool).await
    }

    /// Records a call of `run` as a use of grant `id`; false when the grant is spent.
    pub(crate) async fn use_grant(&self, id: Uuid, run: &str, call_id: &str) -> Result<bool> {
        self.store.use_grant(&self.key, id, run, call_id).await
    }

    /// Ends one of the user's grants; false when they have none by `id`.
    pub(crate) async fn revoke_grant(&self, id: Uuid) -> Result<bool> {
        self.store.revoke_grant(&self.key, id).await
    }
}
