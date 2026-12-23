//! Per-user limits on triage runs and agent wakes; past them events wait, and none is dropped. Times are passed in for tests.

use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

/// The span both limits count over.
const SPAN: Duration = Duration::from_secs(60 * 60);

/// How many of something fit in an hour.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Agent wakes per hour; past it events wait for the next wake.
    pub wakes_per_hour: usize,
    /// Triage runs per hour; past it events wait for the next run.
    pub triages_per_hour: usize,
}

/// The moments something happened within the last span, oldest first.
#[derive(Debug, Default)]
struct Window(VecDeque<Instant>);

impl Window {
    /// Counts one more at `now` unless `max` already happened within the span.
    fn take(&mut self, now: Instant, max: usize) -> bool {
        while self
            .0
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= SPAN)
        {
            self.0.pop_front();
        }

        if self.0.len() >= max {
            return false;
        }

        self.0.push_back(now);
        true
    }

    /// Uncounts the newest one, taken for something that did not happen.
    fn give_back(&mut self) {
        self.0.pop_back();
    }
}

/// Both limits for every user, by user id.
#[derive(Debug)]
pub struct RateLimiter {
    limits: Limits,
    wakes: HashMap<String, Window>,
    triages: HashMap<String, Window>,
}

impl RateLimiter {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            wakes: HashMap::new(),
            triages: HashMap::new(),
        }
    }

    /// Uncounts a wake taken for `user` that started no run.
    pub fn give_back_wake(&mut self, user: &str) {
        if let Some(window) = self.wakes.get_mut(user) {
            window.give_back();
        }
    }

    /// Whether `user` may be woken at `now`, counting it if so.
    pub fn take_wake(&mut self, user: &str, now: Instant) -> bool {
        let max = self.limits.wakes_per_hour;
        self.wakes
            .entry(user.to_owned())
            .or_default()
            .take(now, max)
    }

    /// Whether `user` may start a triage run at `now`, counting it if so.
    pub fn take_triage(&mut self, user: &str, now: Instant) -> bool {
        let max = self.limits.triages_per_hour;
        self.triages
            .entry(user.to_owned())
            .or_default()
            .take(now, max)
    }
}

#[cfg(test)]
#[path = "../../tests/routines_events_limit.rs"]
mod tests;
