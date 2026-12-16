//! Live voice: live mode in the bar and the orb, push to
//! talk, voice notes and the notice card. `thingy_live::Live` decides; `control` runs its
//! effects, with sound from `audio` and words from the server.

mod approvals;
pub(crate) mod avatar;
mod card;
mod control;
mod early;
mod instant;
mod keys;
pub(crate) mod news;
mod note;
mod reader;
mod reply;
pub(crate) mod rows;
mod session;
mod shell;
pub(crate) mod steps;
mod talk;
mod transcribe;

use crate::thingy::Thingy;
use event::LiveEvent;
use session::State;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::AtomicU64};
use thingy_desktop_core::events::{CoreEvent, Events};
pub(crate) use thingy_desktop_core::voice::{asks, audio, event, hotkey, presence};

/// Whether live mode, push to talk and the orb exist. Off, Option never
/// starts live mode and the orb window never opens.
pub(crate) const LIVE_ENABLED: bool = true;

pub use shell::Shell;
pub use thingy_desktop_core::voice::{Answered, NoticeCard, Waiting};

pub struct Voice {
    events: Events,
    shell: Arc<dyn Shell>,
    thingy: Arc<Thingy>,
    state: Mutex<State>,
    /// Counts live sessions.
    lives: AtomicU64,
    /// Counts audio files, so each sentence has its own.
    files: AtomicU64,
}

impl Voice {
    pub fn new(events: Events, shell: Arc<dyn Shell>, thingy: Arc<Thingy>) -> Arc<Self> {
        Arc::new(Self {
            events,
            shell,
            thingy,
            state: Mutex::new(State::default()),
            lives: AtomicU64::new(0),
            files: AtomicU64::new(0),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells the bar and the orb about live mode.
    fn emit(&self, event: LiveEvent) {
        self.events.send(CoreEvent::Live(Box::new(event)));
    }

    fn toast(&self, text: &str) {
        self.emit(LiveEvent::Toast {
            text: text.into(),
            bad: false,
        });
    }

    /// Says why something failed, long enough to read.
    fn toast_failure(&self, text: &str) {
        self.emit(LiveEvent::Toast {
            text: text.into(),
            bad: true,
        });
    }
}
