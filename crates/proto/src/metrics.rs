//! What each of the assistant's agents used, and what the background ones changed.

use crate::{ModelUse, UsageTotals};
use uuid::Uuid;

/// The agent a model call was made by, or a change was made by.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum AgentName {
    /// The turns of chats and routines.
    ChatTurn,
    /// Agents a turn starts.
    SubAgent,
    /// Keeps memories as each turn ends.
    MemoryKeeper,
    /// Reads a finished chat for memories.
    MemoryWatcher,
    /// Reads a finished chat for skills.
    SkillWatcher,
    /// Reads a finished chat for what could go better.
    ImprovementWatcher,
    /// Reviews a chat for skills between turns.
    SkillReview,
    /// Learns from new mail and Slack messages.
    FeedLearner,
    EventTriage,
    ChatTitler,
    Compaction,
    RelationIndexer,
    CategoryFiler,
    LogMerger,
    MemoryCuration,
    ProfileCurator,
    /// Turning text into vectors outside any agent's work; only in a [`UsageBreakdown`].
    Embeddings,
    /// Any other model call.
    Other,
    /// An agent this app does not know.
    #[serde(other)]
    Unknown,
}

/// What an agent did.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum AgentAction {
    MemoryAdded,
    MemoryUpdated,
    MemoryForgotten,
    SkillCreated,
    SkillUpdated,
    FindingRecorded,
    LogsMerged,
    MemoriesCurated,
    MemoriesFiled,
    RelationsIndexed,
    ProfileUpdated,
    EventInformed,
    EventIgnored,
    TriageFailed,
    ChatCompacted,
    ChatTitled,
    RoutineNamed,
    /// An action this app does not know.
    #[serde(other)]
    Unknown,
}

/// What the rows of a [`UsageBreakdown`] are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageGroup {
    Agent,
    Model,
    Provider,
    Chat,
}

/// What one row of a [`UsageBreakdown`] is about.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UsageSubject {
    /// Calls from before agents were recorded have no `agent` and are summed by `job`.
    Agent {
        agent: Option<AgentName>,
        job: Option<ModelUse>,
    },
    Model {
        model: String,
    },
    /// `None` when the call's router did not say who served it.
    Provider {
        provider: Option<String>,
    },
    /// `None` for work outside the caller's chats.
    Chat {
        id: Option<Uuid>,
        title: Option<String>,
    },
    /// The `count` smallest rows, summed.
    Rest {
        count: u32,
    },
}

ffi_structs! {
    /// What one row used.
    pub struct UsageRow {
        pub subject: UsageSubject,
        pub totals: UsageTotals,
        /// Input and output tokens of each time span asked for.
        pub tokens: Vec<u64>,
    }

    /// The caller's model use over time.
    pub struct UsageBreakdown {
        /// The most tokens first; a `Rest` is last.
        pub rows: Vec<UsageRow>,
        /// The agents and models with calls in the whole time, whatever the filters.
        pub agents: Vec<AgentName>,
        pub models: Vec<String>,
        /// The `until` this counts to. A server from before it ignores the one asked for.
        #[serde(default)]
        pub until: Option<i64>,
    }

    /// What one agent used. Calls from before agents were recorded have no
    /// `agent` and are summed by `job`.
    pub struct AgentUsage {
        #[serde(default)]
        pub agent: Option<AgentName>,
        #[serde(default)]
        pub job: Option<ModelUse>,
        pub totals: UsageTotals,
    }

    /// The caller's use per agent over the last 24 hours, 7 days and 30 days.
    pub struct AgentMetrics {
        pub day: Vec<AgentUsage>,
        pub week: Vec<AgentUsage>,
        pub month: Vec<AgentUsage>,
    }

    /// One change an agent made.
    pub struct AgentLogEntry {
        pub id: i64,
        /// Unix time in milliseconds.
        pub at_ms: i64,
        pub agent: AgentName,
        pub action: AgentAction,
        /// The chat it was about; `None` when it had none or it was deleted.
        #[serde(default)]
        pub chat_id: Option<Uuid>,
        #[serde(default)]
        pub chat_title: Option<String>,
        /// The chat it was about is gone.
        #[serde(default)]
        pub chat_deleted: bool,
        /// What changed, in the user's own data.
        #[serde(default)]
        pub detail: Option<String>,
    }

    /// Changes, newest first.
    pub struct AgentLogPage {
        pub entries: Vec<AgentLogEntry>,
        /// What to pass as `before` for older ones; `None` at the end.
        #[serde(default)]
        pub next: Option<i64>,
    }
}
