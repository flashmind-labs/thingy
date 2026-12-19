//! Event feed of a running run, kept in memory only while it is active.

use crate::protocol::{Event, RunEvent, Steered};
use flashmind::core::CancellationToken;
use std::{
    collections::{HashMap, VecDeque},
    mem,
    sync::{Mutex, MutexGuard, PoisonError},
};
use tokio::sync::{broadcast, oneshot};

pub struct LiveRun {
    pub cancel: CancellationToken,
    /// Fires once the run is saved and gone from the live runs.
    pub done: CancellationToken,
    events: Mutex<Vec<Event>>,
    tx: broadcast::Sender<Event>,
    steering: Mutex<Steering>,
}

/// Messages the user sent into a running turn, waiting for the model's next
/// step. Only a turn's model loop takes them, and only while it is `open`.
#[derive(Default)]
struct Steering {
    open: bool,
    waiting: VecDeque<Steer>,
}

/// A message sent into a running turn, answered once the run takes it.
pub struct Steer {
    pub message: String,
    answer: oneshot::Sender<Steered>,
}

impl Steer {
    /// Tells the sender the model will read it on its next step.
    pub fn taken(self) {
        let _ = self.answer.send(Steered::Taken {});
    }

    fn ended(self) {
        let _ = self.answer.send(Steered::Ended {});
    }
}

/// Events a subscriber missed, plus a receiver for the ones that follow.
pub struct Subscription {
    pub backlog: Vec<Event>,
    pub live: broadcast::Receiver<Event>,
}

impl LiveRun {
    pub fn new(cancel: CancellationToken) -> Self {
        let (tx, _) = broadcast::channel(256);
        Self {
            cancel,
            done: CancellationToken::new(),
            events: Mutex::new(Vec::new()),
            tx,
            steering: Mutex::default(),
        }
    }

    /// Hands `message` to the running turn. The answer comes once the turn
    /// takes it before its next model step, or `Ended` when the run does not
    /// take messages or ends first.
    pub fn steer(&self, message: String) -> oneshot::Receiver<Steered> {
        let (answer, taken) = oneshot::channel();
        let steer = Steer { message, answer };
        let mut steering = self.steering();

        if steering.open && !self.cancel.is_cancelled() {
            steering.waiting.push_back(steer);
        } else {
            steer.ended();
        }

        taken
    }

    /// Starts taking messages sent into the run.
    pub fn open_steering(&self) {
        self.steering().open = true;
    }

    /// The messages sent into the run since it last looked, oldest first.
    /// One whose sender stopped waiting is dropped: its app sends it again
    /// as a prompt.
    pub fn take_steers(&self) -> Vec<Steer> {
        let mut steering = self.steering();
        if !steering.open {
            return Vec::new();
        }
        mem::take(&mut steering.waiting)
            .into_iter()
            .filter(|steer| !steer.answer.is_closed())
            .collect()
    }

    /// Takes back the oldest waiting message that reads `message`, answering
    /// its sender `Ended`. False when none waits: the run took it already,
    /// or ended.
    pub fn drop_steer(&self, message: &str) -> bool {
        let dropped = {
            let mut steering = self.steering();
            let at = steering
                .waiting
                .iter()
                .position(|steer| steer.message == message);
            at.and_then(|at| steering.waiting.remove(at))
        };

        dropped.map(Steer::ended).is_some()
    }

    /// Whether a message sent into the run waits to be taken.
    pub fn has_steers(&self) -> bool {
        let steering = self.steering();
        steering.open
            && steering
                .waiting
                .iter()
                .any(|steer| !steer.answer.is_closed())
    }

    /// Stops taking messages; any still waiting are answered `Ended`, so the
    /// app sends them as a prompt.
    pub fn close_steering(&self) {
        let waiting = {
            let mut steering = self.steering();
            steering.open = false;
            mem::take(&mut steering.waiting)
        };

        for steer in waiting {
            steer.ended();
        }
    }

    /// Numbers the event and sends it to every subscriber.
    pub fn push(&self, event: RunEvent) {
        let mut events = self.events();
        let event = Event {
            seq: events.len() as i64 + 1,
            event,
        };
        // No subscribers is fine, the event stays in the backlog.
        let _ = self.tx.send(event.clone());
        events.push(event);
    }

    pub fn subscribe(&self, after: i64) -> Subscription {
        // Hold the lock so no event lands between the backlog and the receiver.
        let events = self.events();
        Subscription {
            backlog: Self::after(&events, after),
            live: self.tx.subscribe(),
        }
    }

    /// Events after `after`, for a subscriber that fell behind the channel.
    pub fn since(&self, after: i64) -> Vec<Event> {
        Self::after(&self.events(), after)
    }

    /// What each tool call of the run showed when it started, by call id.
    pub fn tool_descriptions(&self) -> HashMap<String, String> {
        self.events()
            .iter()
            .filter_map(|event| match &event.event {
                RunEvent::ToolStarted {
                    call_id,
                    description,
                    ..
                } => Some((call_id.clone(), description.clone())),
                _ => None,
            })
            .collect()
    }

    fn after(events: &[Event], after: i64) -> Vec<Event> {
        let start = usize::try_from(after).unwrap_or(0).min(events.len());
        events[start..].to_vec()
    }

    fn steering(&self) -> MutexGuard<'_, Steering> {
        self.steering.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn events(&self) -> MutexGuard<'_, Vec<Event>> {
        self.events.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
