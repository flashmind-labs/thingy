//! What the core tells the windows: one bus each shell listens to and turns
//! into its own updates.

use crate::{
    chat::alerts::AlertView,
    local::LocalStatus,
    state::LinkState,
    voice::{LiveEvent, NoticeCard},
};
use tokio::sync::broadcast;
use uuid::Uuid;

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
    /// A session changed in the local copy of the chats; None when the
    /// lists as a whole changed, as when an alert became a chat.
    SessionsChanged(Option<Uuid>),
    /// A group chat changed in the local copy.
    GroupChanged(Uuid),
    /// The assistant's alerts, read again; None when there are none to
    /// have.
    Alerts(Option<Vec<AlertView>>),
    /// The copy of the chats caught up and some session changed, for what
    /// lists the chats outside the windows, such as the tray's Recent.
    ChatsSynced,
    /// An app the assistant asked for finished signing in, by slug.
    AppConnected(String),
    /// An MCP server's sign-in came back: None when it connected, or why it
    /// did not.
    McpSignedIn(Option<String>),
    /// The palette's index changed: the windows read it again.
    PaletteChanged,
    /// The server on this Mac started, stopped or failed.
    LocalServer(LocalStatus),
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
