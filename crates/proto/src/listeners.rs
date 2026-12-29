//! Event listeners in Settings: connections the server keeps open to outside event streams.

use serde::{Deserialize, Serialize};

/// Where a listener's events come from. Secrets are named, never sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenerSource {
    Tractive {
        email_secret: String,
        password_secret: String,
        signals: Vec<ListenerSignal>,
    },
    Http {
        url: String,
        method: ListenerMethod,
        format: ListenerFormat,
        #[serde(default)]
        auth: Option<ListenerAuth>,
    },
    Websocket {
        url: String,
        #[serde(default)]
        auth: Option<ListenerAuth>,
        /// Sent in this order once connected, with `{{NAME}}` where a secret goes.
        #[serde(default)]
        send: Vec<String>,
    },
    Mqtt {
        host: String,
        port: u16,
        topic: String,
        #[serde(default)]
        login: Option<ListenerLogin>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenerSignal {
    LowBattery,
    Charging,
    TrackerState,
    PowerSavingZone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenerMethod {
    Get,
    Post,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenerFormat {
    JsonLines,
    ServerSentEvents,
}

/// Where a request carries its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenerAuth {
    Bearer { secret: String },
    Basic { username: String, secret: String },
    Header { name: String, secret: String },
    Query { name: String, secret: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenerOp {
    Equals,
    NotEquals,
    Contains,
    AtLeast,
    AtMost,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ListenerValue {
    Bool(bool),
    Number(f64),
    Text(String),
}

/// The routine a listener starts: one the user has, or a new one with this task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenerStarts {
    Routine { id: String },
    Task { task: String },
}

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

/// What `PreviewListener` shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenerPreview {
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
    #[derive(Eq)]
    pub struct ListenerLogin {
        pub username: String,
        pub password_secret: String,
    }

    /// Which messages start the routine; every new one without rules. Fields are JSON pointers,
    /// such as `/device/state`.
    #[derive(Default)]
    pub struct ListenerRules {
        /// All must hold.
        #[serde(default)]
        pub filter: Vec<ListenerCondition>,
        /// Only a change starts the routine.
        #[serde(default)]
        pub on_change: Option<ListenerChange>,
        /// What tells two messages apart; without it, the whole message does.
        #[serde(default)]
        pub id_field: Option<String>,
        /// The only fields the routine gets; all of them when empty.
        #[serde(default)]
        pub include: Vec<String>,
    }

    pub struct ListenerCondition {
        pub field: String,
        pub op: ListenerOp,
        pub value: ListenerValue,
    }

    pub struct ListenerChange {
        pub fields: Vec<String>,
        /// Keeps things apart that share a stream, such as `/device_id`.
        #[serde(default)]
        pub per: Option<String>,
    }

    /// One listener, as Settings lists it.
    pub struct ListenerInfo {
        /// Ids are text, which the web app can read.
        pub id: String,
        pub name: String,
        pub source: ListenerSource,
        pub rules: ListenerRules,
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
