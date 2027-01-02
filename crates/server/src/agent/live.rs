//! Event feed of a running run, kept in memory only while it is active.

use crate::{
    agent::steps::started_arguments,
    protocol::{Event, Mention, RunEvent, Steered, Upload},
    tools::media::{ModelUsed, Services},
};
use flashmind::core::CancellationToken;
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    mem,
    sync::{Mutex, MutexGuard, OnceLock},
};
use tokio::sync::{Notify, broadcast, oneshot};
use uuid::Uuid;

pub struct LiveRun {
    pub cancel: CancellationToken,
    /// Fires once the run is saved and gone from the live runs.
    pub done: CancellationToken,
    events: Mutex<Vec<Event>>,
    tx: broadcast::Sender<Event>,
    steering: Mutex<Steering>,
    steered: Notify,
    /// The services the run's media tools call, once it offers them.
    media: OnceLock<Services>,
    /// The model each media call runs on, by call id.
    models: Mutex<HashMap<String, ModelUsed>>,
}

/// Messages the user sent into a running turn, waiting for the model's next
/// step. Only a turn's model loop takes them, and only while it is `open`.
#[derive(Default)]
struct Steering {
    open: bool,
    waiting: VecDeque<Steer>,
}

/// A message the user sends into a running turn.
#[derive(Default)]
pub struct SteerMessage {
    /// The app's name for it, to take it back by; older apps take a message
    /// back by its text.
    pub id: Option<Uuid>,
    pub text: String,
    /// `data:image/...;base64,` URIs.
    pub images: Vec<String>,
    pub files: Vec<Upload>,
    /// What the user picked in the app's `@` menu.
    pub mentions: Vec<Mention>,
}

impl SteerMessage {
    /// Whether pictures or files come with it.
    pub fn carries(&self) -> bool {
        !self.images.is_empty() || !self.files.is_empty()
    }
}

impl From<String> for SteerMessage {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}

impl From<&str> for SteerMessage {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

/// How an app names a waiting message it takes back.
#[derive(Debug, Clone, Copy)]
pub enum SteerRef<'a> {
    Text(&'a str),
    Id(Uuid),
}

/// A message sent into a running turn, answered once the run takes it.
pub struct Steer {
    pub message: SteerMessage,
    answer: oneshot::Sender<Steered>,
}

impl Steer {
    fn is(&self, wanted: SteerRef<'_>) -> bool {
        match wanted {
            SteerRef::Text(text) => !self.message.carries() && self.message.text == text,
            SteerRef::Id(id) => self.message.id == Some(id),
        }
    }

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
            steered: Notify::new(),
            media: OnceLock::new(),
            models: Mutex::default(),
        }
    }

    /// Hands `message` to the running turn. The answer comes once the turn
    /// takes it before its next model step, or `Ended` when the run does not
    /// take messages or ends first.
    pub fn steer(&self, message: SteerMessage) -> oneshot::Receiver<Steered> {
        let (answer, taken) = oneshot::channel();
        let steer = Steer { message, answer };
        let queued = {
            let mut steering = self.steering();
            let open = steering.open && !self.cancel.is_cancelled();

            if open {
                steering.waiting.push_back(steer);
            } else {
                steer.ended();
            }

            open
        };

        if queued {
            self.steered.notify_waiters();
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

    /// The waiting messages up to the first with pictures or files, for a
    /// loop that reads only text; the others stay for the one that reads them.
    pub fn take_texts(&self) -> Vec<Steer> {
        let mut steering = self.steering();
        if !steering.open {
            return Vec::new();
        }
        steering.waiting.retain(|steer| !steer.answer.is_closed());
        let end = steering
            .waiting
            .iter()
            .position(|steer| steer.message.carries())
            .unwrap_or(steering.waiting.len());
        steering.waiting.drain(..end).collect()
    }

    /// Whether `take_texts` has a message to take.
    pub fn has_texts(&self) -> bool {
        let steering = self.steering();
        steering.open
            && steering
                .waiting
                .iter()
                .find(|steer| !steer.answer.is_closed())
                .is_some_and(|steer| !steer.message.carries())
    }

    /// Takes back the oldest waiting message that is `wanted`, answering its
    /// sender `Ended`. False when none waits: the run took it already, or
    /// ended.
    pub fn drop_steer(&self, wanted: SteerRef<'_>) -> bool {
        let dropped = {
            let mut steering = self.steering();
            let at = steering.waiting.iter().position(|steer| steer.is(wanted));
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

    /// Waits until a message sent into the run is waiting to be taken.
    /// Cancel-safe: dropping it loses no message.
    pub async fn wait_for_steer(&self) {
        loop {
            let notified = self.steered.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();

            if self.has_steers() {
                return;
            }

            notified.await;
        }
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

        self.steered.notify_waiters();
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

    /// Shows that call `call_id` of tool `name` started, and what it was called with.
    pub(crate) fn tool_started(
        &self,
        name: String,
        call_id: String,
        description: String,
        arguments: &Value,
    ) {
        let mut projected_args = if name == crate::tools::media::EDIT {
            std::borrow::Cow::Owned(crate::agent::steps::normalize_image_edit_arguments(
                arguments,
            ))
        } else {
            std::borrow::Cow::Borrowed(arguments)
        };
        let used = self
            .media
            .get()
            .and_then(|services| ModelUsed::of(services, &name, &projected_args));

        if let Some(used) = used {
            projected_args = std::borrow::Cow::Owned(used.name_in(&projected_args));
            crate::lock(&self.models).insert(call_id.clone(), used);
        }

        self.push(RunEvent::ToolStarted {
            name,
            call_id: call_id.clone(),
            description,
        });
        self.push(RunEvent::ToolArguments {
            call_id,
            arguments: started_arguments(&projected_args),
        });
    }

    /// Lets the run say which model each call to a media tool of `services` runs on.
    pub(crate) fn offer_media(&self, services: Services) {
        // A run offers its media tools once.
        let _ = self.media.set(services);
    }

    /// The model each media call of the run ran on, by call id.
    pub(crate) fn models_used(&self) -> HashMap<String, ModelUsed> {
        crate::lock(&self.models).clone()
    }

    /// Tells the apps, once a run, that the reply can hold a chat that another person shared.
    pub(crate) fn tell_read_shared(&self) {
        if !self.told_read_shared() {
            self.push(RunEvent::ReadShared {});
        }
    }

    /// Whether `tell_read_shared` was called, so the turn is one that is marked for it.
    pub(crate) fn told_read_shared(&self) -> bool {
        let told = |event: &Event| event.event == RunEvent::ReadShared {};
        self.events().iter().any(told)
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
        crate::lock(&self.steering)
    }

    fn events(&self) -> MutexGuard<'_, Vec<Event>> {
        crate::lock(&self.events)
    }
}
