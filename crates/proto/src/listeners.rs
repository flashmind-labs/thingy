//! Event listeners in Settings, which shows them: connections the server keeps open to outside
//! event streams. Only the assistant sets them up.

use serde::{Deserialize, Serialize};

/// How a listener is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenerState {
    Off,
    /// On, but closed: its routine, or the topic of listener events, is off or gone.
    RoutineOff,
    Connecting,
    Connected,
    /// Lost its connection and tries again by itself.
    Retrying,
    /// Stopped until its settings or its secrets change.
    NeedsUser,
    /// A state this app does not know.
    #[serde(other)]
    Unknown,
}

/// What `WatchListener` shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenerWatch {
    Connected {},
    /// One message as the source sent it, without the secrets.
    Message {
        text: String,
    },
    /// It is over, and why.
    Ended {
        why: String,
    },
}

wire_structs! {
    /// One listener, as Settings lists it.
    #[derive(Eq)]
    pub struct ListenerInfo {
        /// Ids are text, which the web app can read.
        pub id: String,
        pub name: String,
        /// What it is and the hosts it connects to, such as `WebSocket at stream.example.com`.
        pub source: String,
        /// Which messages start its routine, in words.
        pub starts_for: String,
        /// Whether `WatchListener` shows what its source says. A pet tracker says where it is.
        pub can_watch: bool,
        pub routine_id: String,
        pub enabled: bool,
        pub state: ListenerState,
        /// Why it is not connected, when it tried.
        #[serde(default)]
        pub why: Option<String>,
        /// How often it may start its routine in an hour, and how often it did in the last one.
        pub wakes_per_hour: u32,
        pub wakes_used: u32,
        /// Its events held back until it may start its routine again.
        pub waiting: u32,
        /// When an event of its last passed the rules, in milliseconds since the Unix epoch.
        #[serde(default)]
        pub last_event_at: Option<i64>,
    }
}
