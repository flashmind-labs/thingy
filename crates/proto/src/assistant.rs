//! What the assistant keeps for the user: what Thingy remembers about them,
//! the skills it learns, and crons with the places they can start on.

use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RoutineThread {
    Fresh,
    Existing { chat: Uuid },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotMemoryEdit {
    pub previous: BTreeMap<String, String>,
    pub notes: BTreeMap<String, String>,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::Display,
    strum::EnumString,
    strum::AsRefStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ProfileSection {
    About,
    Likes,
    Dislikes,
    Preferences,
    CurrentLocation,
    PlacesVisited,
    Work,
    Routines,
    #[serde(other)]
    #[strum(disabled)]
    Unknown,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::Display,
    strum::EnumString,
    strum::AsRefStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ProfileSource {
    User,
    Curated,
    Memory,
    #[serde(other)]
    #[strum(disabled)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImprovementStatus {
    Queued,
    Running,
    Pausing,
    Paused,
    Completed,
    Failed,
    #[serde(other)]
    Unknown,
}

/// What a saved dashboard is drawn from.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    strum::Display,
    strum::EnumString,
    strum::IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum DashboardFormat {
    /// OpenUI Lang, which the app draws natively.
    #[default]
    Openui,
    /// A web page, read with `GetDashboardFile`.
    Html,
    #[serde(other)]
    #[strum(disabled)]
    Unknown,
}

ffi_structs! {
    /// A bounded activity log, without copies of source messages or memory text.
    pub struct ImprovementEvent {
        pub at: String,
        pub message: String,
        pub memory_id: Option<String>,
    }

    pub struct MemoryImprovement {
        pub id: Uuid,
        pub status: ImprovementStatus,
        pub automatic: bool,
        pub sources: bool,
        #[serde(default)]
        pub source_reads: u32,
        #[serde(default)]
        pub source_unavailable: bool,
        pub started: String,
        pub updated: String,
        pub total: u32,
        pub relations: u32,
        pub observations: u32,
        pub skipped: u32,
        #[serde(default)]
        pub folded: u32,
        #[serde(default)]
        pub pruned: u32,
        #[serde(default)]
        pub can_undo: bool,
        #[serde(default)]
        pub undone: bool,
        pub batches: u32,
        pub activity: Vec<ImprovementEvent>,
    }

    /// One mention. The id is stable across names for the same entity.
    pub struct MemoryEntity {
        pub id: Uuid,
        pub name: String,
        pub kind: String,
        pub aliases: Vec<String>,
    }

    /// The annotation for a memory in ListMemories.
    pub struct MemoryLink {
        pub id: String,
        pub scope: String,
        pub subject: Option<MemoryEntity>,
        pub predicate: String,
        pub object: Option<MemoryEntity>,
    }

    pub struct MemoryAudit {
        pub links: Vec<MemoryLink>,
        pub reviewed: Vec<String>,
    }

    /// The server assigns an id for a new name.
    pub struct MemoryEndpoint {
        pub id: Option<Uuid>,
        pub name: String,
        pub kind: String,
    }

    pub struct MemoryRelation {
        pub subject: Option<MemoryEndpoint>,
        pub predicate: String,
        pub object: Option<MemoryEndpoint>,
    }

    pub struct Memory {
        pub id: String,
        pub content: String,
        pub category: String,
        pub source: MemorySource,
        /// `YYYY-MM-DD` of the last change.
        pub updated: String,
        /// `YYYY-MM-DD` bounds of a fact that only holds for a while, like a trip.
        pub valid_from: Option<String>,
        pub valid_until: Option<String>,
        /// The words in the chat, email or Slack message the memory came from.
        #[serde(default)]
        pub quote: Option<String>,
        /// RFC 3339 in UTC of when it happened or was said, to the hour.
        #[serde(default)]
        pub at: Option<String>,
        /// What it records: fact, preference, person, plan, event, action or decision.
        #[serde(default)]
        pub kind: Option<String>,
        /// The `ChatInfo::id` of the user's chat it was learned in, while that chat exists.
        #[serde(default)]
        pub chat: Option<Uuid>,
        /// Whether it was learned in a chat that has since been deleted.
        #[serde(default)]
        pub chat_deleted: bool,
    }

    /// An earlier version of a memory, or a memory marked no longer true.
    pub struct MemoryVersion {
        pub id: String,
        /// The `Memory::id` it is history of: the memory that replaced it, or its own id when
        /// it was forgotten.
        pub memory_id: String,
        /// What it said.
        pub content: String,
        /// RFC 3339 in UTC of when it happened or was said, to the hour.
        pub at: Option<String>,
        /// What it recorded: fact, preference, person, plan, event, action or decision.
        pub kind: Option<String>,
        /// RFC 3339 in UTC of when it was replaced or forgotten, when known.
        pub replaced_at: Option<String>,
        /// Why it was replaced or forgotten, when that was said.
        pub reason: Option<String>,
        /// Whether it was marked no longer true rather than replaced.
        pub forgotten: bool,
    }

    /// One read of a mailbox or calendar, and the memories it added or
    /// confirmed. A memory a later read confirms moves to that read.
    pub struct MemoryRead {
        pub id: String,
        /// The app that was read, such as "Gmail" or "Outlook calendar".
        pub source: String,
        /// RFC 3339 of when the read finished.
        pub finished_at: String,
        /// The `Memory` ids, in the order `ListMemories` gives them.
        pub memories: Vec<String>,
    }
}

ffi_enum! {
    /// Who a memory came from: the user saying so, Thingy picking it up from a
    /// chat, or Thingy reading it in the user's email or Slack.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[derive(strum::AsRefStr, strum::IntoStaticStr)]
    #[derive(strum::EnumString)]
    pub enum MemorySource {
        #[strum(serialize = "user")]
        0 User {}
        #[strum(serialize = "learned")]
        1 Learned {}
        #[strum(serialize = "email")]
        2 Email {}
        #[strum(serialize = "slack")]
        3 Slack {}
    }
}

ffi_structs! {
    /// A way of doing something that Thingy learned from how the user, or a
    /// group, asks for it. Thingy writes and updates them on its own.
    pub struct Skill {
        pub id: String,
        pub name: String,
        /// One line on when it applies.
        pub description: String,
        /// The instructions, in Markdown.
        pub body: String,
        /// The group it belongs to; both `None` for the user's own.
        pub group_id: Option<String>,
        pub group_name: Option<String>,
        /// A paused skill stays, but Thingy does not use it.
        pub enabled: bool,
        /// How many times Thingy used it.
        pub uses: u32,
        /// RFC 3339.
        pub last_used: Option<String>,
        /// RFC 3339 of the last change.
        pub updated_at: String,
        /// Whether the user changed it last, rather than Thingy.
        pub edited: bool,
        /// Whether an earlier version is kept for `UndoSkill`.
        pub can_undo: bool,
        /// RFC 3339 of when the server switched it off for going unused;
        /// `None` when on, or switched off by the user.
        #[serde(default)]
        pub retired_at: Option<String>,
    }

    /// A memory that is about something other than the user.
    pub struct ScopedMemory {
        /// The `Memory::id`.
        pub id: String,
        pub scope: MemoryScope,
    }
}

ffi_enum! {
    /// What a memory is about when it is not the user: a machine by its key,
    /// with its name while the machine is known; a project, such as a
    /// repository, by the name Thingy knows it by; or one of the user's
    /// accounts by app, such as `github`.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum MemoryScope {
        0 Machine { id: String, name: Option<String> }
        1 Project { name: String }
        2 Account { app: String }
    }
}

ffi_enum! {
    /// Arriving at a saved place or leaving it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum PlaceCrossing {
        0 Arrive {}
        1 Leave {}
    }
}

ffi_structs! {
    /// A place the user saved by name, such as Home or Gym, that routines can
    /// start on arriving at or leaving.
    pub struct Place {
        pub id: String,
        pub name: String,
        pub latitude: f64,
        pub longitude: f64,
        /// Within this many metres counts as being there.
        pub radius: u32,
        /// A street address or area name, when known.
        pub address: Option<String>,
        pub created_at: String,
        /// Whether the phone's last location was there.
        pub here: bool,
        /// When the phone was last there.
        pub last_here_at: Option<String>,
        /// How many routines start on arriving at or leaving it.
        pub routines: u32,
    }

    pub struct Cron {
        #[serde(default)]
        pub fresh_thread: bool,
        pub id: String,
        pub label: String,
        pub prompt: String,
        /// RFC 3339 for a one-off, a place trigger as `CreateCron` describes,
        /// else a cron expression.
        pub schedule: String,
        pub enabled: bool,
        pub created_at: String,
        pub run_once: bool,
        pub last_run_at: Option<String>,
        pub next_run_at: Option<String>,
        /// The routine's dedicated chat, when assigned.
        #[serde(default)]
        pub chat_id: Option<String>,
        /// The custom bot this routine wakes, when assigned.
        #[serde(default)]
        pub bot_id: Option<String>,
    }

    /// A user-defined custom bot with its own persona, goal, and scoped tools.
    pub struct Bot {
        #[serde(default)]
        pub memories: BTreeMap<String, String>,
        pub id: String,
        pub name: String,
        pub description: String,
        pub instructions: String,
        pub avatar_color: String,
        /// Optional model override id; `None` uses the server's default pick.
        #[serde(default)]
        pub model: Option<String>,
        /// Connected app slugs this bot may use (for example `gmail`, `fastmail`).
        #[serde(default)]
        pub apps: Vec<String>,
        /// Custom MCP server ids this bot may use (for example `mcp_linear`).
        #[serde(default)]
        pub mcp_servers: Vec<String>,
        /// Built-in capability groups enabled for this bot (`memory`, `web`,
        /// `files`, `shell`, `routines`, `webhooks`, `charts`, `screen`).
        #[serde(default)]
        pub builtin_tools: Vec<String>,
        pub enabled: bool,
        pub created_at: String,
        pub updated_at: String,
    }

    /// A persistent interactive dashboard saved by a chat session.
    pub struct Dashboard {
        pub id: String,
        pub title: String,
        /// One-line summary shown under the title, empty when omitted.
        #[serde(default)]
        pub description: String,
        /// The OpenUI Lang source rendered natively on the desktop. For another format, a
        /// notice for apps that do not know `format`.
        pub source: String,
        #[serde(default)]
        pub format: DashboardFormat,
        /// The chat that created or last updated this dashboard, when still present.
        #[serde(default)]
        pub chat_id: Option<String>,
        /// RFC 3339 timestamps.
        pub created_at: String,
        pub updated_at: String,
    }

    /// One structured entry in the user's profile (about, likes, dislikes, places, etc.).
    pub struct ProfileEntry {
        pub id: String,
        pub section: ProfileSection,
        pub text: String,
        #[serde(default)]
        pub detail: Option<String>,
        pub source: ProfileSource,
        #[serde(default)]
        pub memory_ids: Vec<String>,
        pub updated_at: String,
    }

    /// A relationship connecting a person to another entity (person, place, org, project, pet, thing).
    pub struct PersonRelation {
        pub predicate: String,
        pub target_name: String,
        pub target_kind: String,
        #[serde(default)]
        pub target_entity_id: Option<Uuid>,
        #[serde(default)]
        pub memory_id: Option<String>,
        /// True when the related entity is the subject of the predicate rather than the person.
        #[serde(default)]
        pub incoming: bool,
    }

    /// A profile of a person in the user's life, how they relate, and what they connect to.
    pub struct PersonProfile {
        pub id: String,
        #[serde(default)]
        pub entity_id: Option<Uuid>,
        pub name: String,
        #[serde(default)]
        pub relation: String,
        #[serde(default)]
        pub summary: String,
        #[serde(default)]
        pub aliases: Vec<String>,
        #[serde(default)]
        pub facts: Vec<String>,
        #[serde(default)]
        pub relations: Vec<PersonRelation>,
        #[serde(default)]
        pub memory_ids: Vec<String>,
        pub source: ProfileSource,
        pub updated_at: String,
    }

    /// The last reported location fix for the user.
    pub struct LocationSnapshot {
        #[serde(default)]
        pub place: Option<String>,
        pub latitude: f64,
        pub longitude: f64,
        pub timezone: String,
        pub updated_at: String,
    }

    /// One timestamped step from the profile organizer agent.
    pub struct ProfileActivityEvent {
        /// RFC 3339 timestamp of the step.
        pub at: String,
        /// Short category: `index`, `graph`, `profile`, `person`, `summary`, or `error`.
        pub kind: String,
        /// Human-readable description of what happened.
        pub message: String,
    }

    /// The user's live profile: timezone, location, saved places, curated profile entries, and people.
    pub struct UserProfile {
        pub timezone: String,
        #[serde(default)]
        pub timezone_set: bool,
        #[serde(default)]
        pub location: Option<LocationSnapshot>,
        #[serde(default)]
        pub places: Vec<Place>,
        #[serde(default)]
        pub entries: Vec<ProfileEntry>,
        #[serde(default)]
        pub people: Vec<PersonProfile>,
        #[serde(default)]
        pub last_curated_at: Option<String>,
        #[serde(default)]
        pub curating: bool,
        /// Live steps while organizing, or the last completed run's activity log.
        #[serde(default)]
        pub activity: Vec<ProfileActivityEvent>,
        /// Short plain-text summary (or failure reason) from the last organizer run.
        #[serde(default)]
        pub last_summary: Option<String>,
    }
}
