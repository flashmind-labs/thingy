//! What the core tells the windows: one bus each shell listens to and turns
//! into its own updates.

use crate::{
    state::LinkState,
    voice::{LiveEvent, NoticeCard},
};
use tokio::sync::broadcast;

/// How many events a slow listener may fall behind before it misses some.
const BACKLOG: usize = 256;

/// Something the windows show changed.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreEvent {
    /// The link to the server changed.
    LinkState(LinkState),
    /// This computer signed out of the server (true) or back in (false).
    SignedOut(bool),
    /// The app connected to its assistant; true when it moved to another
    /// server.
    AssistantConnected(bool),
    /// A `thingy://assistant` link did not connect, and why.
    AssistantFailed(String),
    /// A `thingy://login` link did not sign in, and why.
    LoginFailed(String),
    /// Live mode changed, for the bar and the orb.
    Live(Box<LiveEvent>),
    /// The orb's card for a new notice came up, or went (None).
    NoticeCard(Option<NoticeCard>),
}

/// The bus. Clones send on the same one.
#[derive(Debug, Clone)]
pub struct Events {
    sender: broadcast::Sender<CoreEvent>,
}

impl Events {
    pub fn new() -> Self {
        Self {
            sender: broadcast::channel(BACKLOG).0,
        }
    }

    /// Tells every listener. With none listening there is nobody to tell.
    pub fn send(&self, event: CoreEvent) {
        let _ = self.sender.send(event);
    }

    /// A listener that hears what is sent from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.sender.subscribe()
    }
}

impl Default for Events {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "tests/events.rs"]
mod tests;
