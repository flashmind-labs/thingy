//! Per-user hourly limits on triage runs and agent wakes; past them events wait, and none is
//! dropped. The counts are in the database, so a restart does not start them over.

use crate::app::App;

/// How many of something fit in an hour.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Agent wakes per hour; past it events wait for the next wake.
    pub wakes_per_hour: usize,
    /// Triage runs per hour; past it events wait for the next run.
    pub triages_per_hour: usize,
}

/// A run events start that has an hourly limit.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, strum::AsRefStr, strum::Display, strum::IntoStaticStr,
)]
#[strum(serialize_all = "snake_case")]
pub(crate) enum LimitedRun {
    /// The main agent woken by events.
    Wake,
    /// The triage agent.
    Triage,
}

impl Limits {
    fn of(self, run: LimitedRun) -> usize {
        match run {
            LimitedRun::Wake => self.wakes_per_hour,
            LimitedRun::Triage => self.triages_per_hour,
        }
    }
}

/// Whether `user` may start `run` now, counting it if so; not when the count is unreadable.
pub(super) async fn take(app: &App, user: &str, run: LimitedRun) -> bool {
    let max = app.events.limits().of(run);

    match app.store.take_event_run(user, run, max).await {
        Ok(taken) => taken,
        Err(error) => {
            log::warn!("events: unable to count a {run}: {error:#}; user={user}");
            false
        }
    }
}

/// Uncounts a `run` taken for `user` that did not start.
pub(super) async fn give_back(app: &App, user: &str, run: LimitedRun) {
    if let Err(error) = app.store.give_back_event_run(user, run).await {
        log::warn!("events: unable to uncount a {run}: {error:#}; user={user}");
    }
}
