//! Live voice without a window: live mode in the bar and the orb, push to
//! talk, voice notes and the notice card; the microphone and player,
//! whether a call has the microphone, the Option key, what the bar and the
//! orb hear about live mode, and the avatar's geometry and motion.
//! `thingy_live::Live` decides; `control` runs its effects, with sound from
//! `audio` and words from the server. The windows around it are the
//! shell's, through `Shell`.

mod ahead;
mod approvals;
pub mod asks;
pub mod audio;
pub mod avatar;
mod card;
mod control;
mod early;
pub mod event;
pub mod hotkey;
mod instant;
mod keys;
pub mod news;
mod note;
pub mod presence;
mod reader;
mod reply;
pub mod rows;
mod session;
mod shell;
pub mod steps;
mod talk;
mod transcribe;

pub use event::{Answered, LiveEvent, NotWaitingApproval, NoticeCard, Waiting};
pub use news::{RunNews, ToolNews};
pub use shell::Shell;

use crate::{
    events::{CoreEvent, Events},
    thingy::Thingy,
};
use session::State;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::AtomicU64};
use tokio::runtime::Handle;

/// Whether live mode, push to talk and the orb exist. Off, Option never
/// starts live mode and the orb window never opens.
pub const LIVE_ENABLED: bool = false;

pub struct Voice {
    events: Events,
    shell: Arc<dyn Shell>,
    thingy: Arc<Thingy>,
    /// Where live mode's tasks run, from any thread: the Option key's, the
    /// main thread or a window's.
    runtime: Handle,
    state: Mutex<State>,
    /// Counts live sessions.
    lives: AtomicU64,
    /// Counts audio files, so each sentence has its own.
    files: AtomicU64,
}

impl Voice {
    pub fn new(
        events: Events,
        shell: Arc<dyn Shell>,
        thingy: Arc<Thingy>,
        runtime: Handle,
    ) -> Arc<Self> {
        Arc::new(Self {
            events,
            shell,
            thingy,
            runtime,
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
