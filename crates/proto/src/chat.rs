//! Chats with the assistant: runs and their events, history, approvals and notices.

mod cards;
mod choices;
mod group_chats;
mod media;
mod research;
pub mod search;
mod secrets;

pub use cards::*;
pub use choices::*;
pub use group_chats::*;
pub use media::*;
pub use research::*;
pub use secrets::*;

use crate::{AutoPick, EmailRef, ReasoningLevel};
use std::time::SystemTime;
use uuid::Uuid;

/// What a [`Mention`] points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MentionKind {
    /// `id` is a `PersonProfile::id`.
    Person,
    /// `id` is an `AppIntegration::slug` or a `McpServer::id`.
    App,
    /// `id` is a `Session::id`.
    Chat,
    /// `id` is a `Cron::id`.
    Routine,
    /// `id` is a `Skill::id`.
    Skill,
    /// `id` is a picture `FileRef::id` or `ImageRef::id` kept in the chat.
    Picture,
    /// `id` is a model that makes pictures or video, as `service:model`.
    Model,
    /// A kind this build does not know; the server ignores it.
    #[serde(other)]
    Unknown,
}

ffi_structs! {
    /// Something of the user's they picked in a message's `@` menu, so the
    /// assistant knows exactly which one the message means.
    pub struct Mention {
        pub kind: MentionKind,
        pub id: String,
        /// The label inserted after `@` in the message text; empty from older apps.
        #[serde(default)]
        pub name: String,
    }

    /// Something from one of the user's apps worth knowing, as `ListUpdates`
    /// lists it.
    pub struct AppUpdate {
        pub id: i64,
        /// One line, such as "Your TestFlight build is ready."
        pub summary: String,
        /// The app's slug, as `AppIntegration::slug` gives it, such as `gmail`.
        /// Empty when the events it came from are gone.
        pub app: String,
        /// How the user knows the app, such as "Gmail"; empty with `app`.
        pub app_name: String,
        /// When the triage agent decided to tell.
        pub at: SystemTime,
    }

    /// What the assistant told the user on its own, as `ListAlerts` lists it.
    pub struct Alert {
        /// Its session. Sending a message there makes it a chat.
        pub session_id: Uuid,
        /// A few words, such as "Arrived in Girona".
        pub title: String,
        /// Where it came from, such as "Places".
        pub source: String,
        /// What Thingy said, in plain text.
        pub text: String,
        pub read: bool,
        pub at: SystemTime,
    }

    /// An approval waiting in one chat, as `ListPendingApprovals` lists it.
    pub struct ChatApproval {
        pub session_id: Uuid,
        /// The chat's title; empty when the chat is gone.
        pub session_title: String,
        pub pending: PendingApproval,
    }

    /// A problem the improvement watcher found in users' chats, as
    /// `ListFindings` lists it. The same problem in other chats counts here
    /// once more rather than coming again.
    pub struct Finding {
        pub id: String,
        /// What went wrong: `correction`, `failed_tool`, `wrong_tool`,
        /// `could_have_found`, `loop`, `slow`, `gave_up` or `other`. Show one
        /// this app does not know as other.
        pub kind: String,
        pub summary: String,
        /// How to make it happen again.
        pub steps: String,
        /// Where it likely comes from: `prompt`, `tool_schema`, `missing_tool`,
        /// `model` or `other`.
        pub cause: String,
        /// Why the watcher thinks so.
        pub cause_detail: String,
        /// What it proposes to change.
        pub fix: String,
        pub status: FindingStatus,
        /// How many times it was seen.
        pub seen: u32,
        pub first_seen: SystemTime,
        pub last_seen: SystemTime,
        /// The caller's chat it was last seen in, `None` when it was only seen
        /// in other users' chats.
        pub session_id: Option<Uuid>,
        /// The ids of the first and last messages of that chat that show it
        /// (`ChatMessage::id`); both 0 without a chat.
        pub first_message: i64,
        pub last_message: i64,
    }
}

ffi_enum! {
    /// Where the user left a finding.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum FindingStatus {
        0 Open {}
        1 Resolved {}
        2 Dismissed {}
    }
}

ffi_structs! {
    /// What a tool step showed while it ran, as `GetToolLabels` lists it.
    pub struct ToolLabel {
        pub call_id: String,
        /// The `RunEvent::ToolStarted` `description` of the call.
        pub description: String,
    }

    /// What a tool call was called with, as `GetToolArguments` lists it.
    pub struct ToolArguments {
        pub call_id: String,
        /// The call's arguments as JSON, cut to 8 KiB, so maybe not whole.
        pub arguments: String,
    }

    /// What a tool call returned, as `GetToolOutput` answers it.
    pub struct ToolOutput {
        /// Cut to at most 16 KiB.
        pub output: String,
    }

    /// A sub-agent or background job of a chat, as `ListWork` lists it.
    pub struct WorkItem {
        /// As the agent writes it, such as "w12". `CancelWork` takes it.
        pub id: String,
        pub kind: WorkKind,
        /// What it was asked to do, cut short.
        pub task: String,
        pub started_at: SystemTime,
        /// What it did last, such as the tool it called. Empty before its
        /// first step.
        pub step: String,
        /// How it ended; `None` while it runs.
        pub outcome: Option<WorkOutcome>,
    }

    /// How a sub-agent or job ended.
    pub struct WorkOutcome {
        pub ok: bool,
        /// Its report or result, or why it failed.
        pub text: String,
    }
}

ffi_enum! {
    /// What runs in the background: a sub-agent the agent started, or one
    /// slow tool call it moved there.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum WorkKind {
        0 Agent {}
        1 Job {}
    }
}

ffi_structs! {
    /// A web page a reply used: one Thingy read, or a search result.
    pub struct WebSource {
        /// An http(s) URL.
        pub url: String,
        /// The page's title, empty when unknown.
        pub title: String,
    }

    /// Words of a chat the user marked, as `ListHighlights` lists them.
    pub struct Highlight {
        pub id: Uuid,
        pub session_id: Uuid,
        /// The chat's title.
        pub title: String,
        /// When a message of the marked turn was sent, in milliseconds since the Unix epoch.
        pub at: i64,
        /// Where `text` starts in the turn's words as the app shows them, in UTF-16 units. A
        /// guess to look near: the app looks for `text` itself.
        pub start: u32,
        /// The marked words, as shown.
        pub text: String,
        /// The marked words as Markdown, to show them away from their chat.
        pub markdown: String,
        /// In milliseconds since the Unix epoch.
        pub created_at: i64,
    }

    /// A memory included in the model context that still has the same text.
    pub struct MemoryReference {
        pub id: String,
        /// The first 160 characters of the memory.
        pub content: String,
    }

    /// The memories included in one turn's context.
    pub struct TurnMemories {
        /// The opening message timestamp in milliseconds, as in `TurnSources`.
        pub message: i64,
        pub memories: Vec<MemoryReference>,
    }

    /// The web pages one turn used, pages read first, at most `MAX_SOURCES`.
    pub struct TurnSources {
        /// The `HistoryEntry::User` `timestamp` of the turn.
        pub message: i64,
        pub sources: Vec<WebSource>,
    }
}

/// The most sources a reply shows.
pub const MAX_SOURCES: usize = 6;

ffi_structs! {
    /// The agent one turn ran as.
    pub struct TurnAgent {
        /// The `HistoryEntry::User` `timestamp` of the turn.
        pub message: i64,
        /// The agent's name, like "Shopping". `None` for General and for a turn
        /// that ran without agents.
        pub agent: Option<String>,
    }
}

ffi_enum! {
    /// One entry of a run's event stream. `RunFinished` carries the session's
    /// `updated_at` once the run saved its turn, `None` when it saved none:
    /// the phone that streamed the run already holds that version.
    /// `Compacting` says the agent summarizes the chat's older messages
    /// before it goes on, which streams nothing for a while, and
    /// `Compacted` that it is done; only a stream asked with `progress`
    /// carries them. `AgentStarted` says which model runs the agent of
    /// `spawn_agent` call `call_id` and its whole task; only a stream asked
    /// with `agents` carries it. `ReadShared` says that the turn's reply can
    /// repeat a chat that another person shared, as `TurnInfo::read_shared`;
    /// only a stream asked with `read_shared` carries it. It comes once a run,
    /// before any reply text it is about, and counts for the whole turn.
    /// `ToolArguments` says what the started call `call_id` was called with, as
    /// JSON with its secrets blanked and long values cut; only a stream asked
    /// with `tool_arguments` carries it.
    #[derive(Debug, Clone, PartialEq)]
    pub enum RunEvent {
        0 TextDelta { delta: String }
        1 ToolStarted { name: String, call_id: String, description: String }
        2 ToolResult { name: String, call_id: String, output: String, success: bool }
        3 Usage { usage: Usage }
        4 Error { message: String }
        5 DeviceQuery { query_id: String, query: DeviceQuery }
        6 RunFinished { status: String, updated_at: Option<SystemTime> }
        7 RunStarted { run_id: String, session_id: String }
        8 ReasoningDelta { delta: String }
        9 MemoryScore { probability: f64 }
        10 AutoPicked { pick: AutoPick }
        11 Transcript { text: String }
        12 Sources { sources: Vec<WebSource> }
        13 Compacting {}
        14 Compacted {}
        15 AgentStarted { call_id: String, model: String, task: String }
        16 ReadShared {}
        17 ToolArguments { call_id: String, arguments: String }
    }
}

/// The tool a chat turn spawns an agent with, for one part of its work.
pub const SPAWN_AGENT: &str = "spawn_agent";

/// Joins a spawned agent's own tool calls to it: they stream as `ToolStarted`
/// and `ToolResult` events of the turn whose `call_id` is
/// `agent_step_id(spawn call, own call)`. Apps that know it draw them inside
/// the agent's step; older ones as steps of the turn.
const AGENT_STEP: &str = "::";

/// The `call_id` of call `call` of the agent `agent`, the `spawn_agent` call
/// that started it.
pub fn agent_step_id(agent: &str, call: &str) -> String {
    format!("{agent}{AGENT_STEP}{call}")
}

/// The `spawn_agent` call whose agent made the call `call_id`, `None` for a
/// call of the turn itself.
pub fn agent_of_step(call_id: &str) -> Option<&str> {
    call_id
        .split_once(AGENT_STEP)
        .map(|(agent, _)| agent)
        .filter(|agent| !agent.is_empty())
}

ffi_enum! {
    /// Work the server asks the phone to do during a run. `Approve` asks the user to
    /// allow a tool call, answered as `{"decision": "allow"}`, where the
    /// decision is `allow`, `always` or `deny`. `Browser` and `MacFiles` are
    /// unused: the agent no longer drives the in-app browser or reads Mac
    /// files, so the server never sends them. They stay so released apps
    /// still decode the enum. `Secret` asks the user for a password or code
    /// for a command session, answered with `AnswerSecret`; only streams
    /// whose request set `secrets` carry it. `Choice` asks the user to pick
    /// an answer, answered with `AnswerChoice` or a message sent into the
    /// turn; only streams whose request set `choices` carry it.
    #[derive(Debug, Clone, PartialEq)]
    pub enum DeviceQuery {
        0 Contacts { name: String }
        1 Browser { command: BrowserCommand }
        3 Approve { approval: Approval }
        4 MacFiles { command: MacFileCommand }
        5 Secret { ask: SecretAsk }
        6 Choice { ask: ChoiceAsk }
    }
}

ffi_enum! {
    /// What Thingy asks the Mac app to do with the user's files. Paths are
    /// absolute or start at `~`, and stay under the home folder. `List`
    /// answers a folder's entries as a JSON list of `name`, `folder`, `size`
    /// and `modified`; `Find` the paths under `folder` whose name contains
    /// `name`, as a JSON list; `Read` a file as JSON with `name`, `mime`,
    /// `size` and base64 `data`, up to 5 MB. Unused: kept for
    /// wire compatibility with released apps, never sent.
    #[derive(Debug, Clone, PartialEq)]
    pub enum MacFileCommand {
        0 List { path: String }
        1 Find { name: String, folder: String }
        2 Read { path: String }
    }
}

ffi_structs! {
    /// A tool call that waits for the user's OK, as the phone shows it.
    pub struct Approval {
        /// The app's name, such as "Fastmail".
        pub app: String,
        /// What the tool does, such as "send email".
        pub action: String,
        /// The call's arguments, labelled for reading.
        pub fields: Vec<ApprovalField>,
        /// Every argument the call sends, as JSON, with secret values and
        /// signed link queries masked: an object for one call, a list of
        /// them for a card over several. Empty from servers before it and
        /// for a card with nothing to show.
        #[serde(default)]
        pub arguments: String,
    }

    pub struct ApprovalField {
        pub label: String,
        pub value: String,
        /// Which of the items the action is on this field describes, from 1,
        /// such as one of several emails it moves; `None` for the card as a
        /// whole. Defaults so a card from before items still decodes, and an
        /// app from before them shows every field in one list.
        #[serde(default)]
        pub item: Option<u32>,
        /// The email this field's item is, for the app to open with
        /// `ReadEmail`; `None` for anything else and from servers before it.
        #[serde(default)]
        pub email: Option<EmailRef>,
    }

    /// An approval a run is waiting on, carried by a `Notice` so the phone can
    /// answer it from the notification.
    pub struct PendingApproval {
        pub run_id: String,
        pub query_id: String,
        pub approval: Approval,
    }
}

ffi_enum! {
    /// What became of a `SteerRun` message: `Taken` once it is in the run,
    /// before the model's next step; `Ended` when the run ended first or
    /// takes no messages, so the app sends it as a prompt.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Steered {
        0 Taken {}
        1 Ended {}
    }
}

ffi_enum! {
    /// The user's answer to an `Approval`. `Always` also stops asking for
    /// that action.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[derive(strum::AsRefStr, strum::IntoStaticStr)]
    pub enum ApprovalDecision {
        #[strum(serialize = "deny")]
        0 Deny {}
        #[strum(serialize = "allow")]
        1 Allow {}
        #[strum(serialize = "always")]
        2 Always {}
    }
}

ffi_enum! {
    /// An action for the in-app browser on the phone. Unused: kept for wire
    /// compatibility with released apps, never sent.
    #[derive(Debug, Clone, PartialEq)]
    pub enum BrowserCommand {
        0 Navigate { url: String }
        1 Click { selector: String }
        2 Type { selector: String, text: String }
        3 Scroll { direction: ScrollDirection }
        4 GetText { selector: String }
        5 GetPageInfo {}
        6 Back {}
        7 Forward {}
        8 Reload {}
        9 ReadPage {}
        10 ClickElement { index: u32 }
        11 TypeElement { index: u32, text: String, submit: bool }
        12 WaitFor { selector: String }
    }
}

ffi_enum! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ScrollDirection {
        0 Up {}
        1 Down {}
    }
}

ffi_enum! {
    /// The phone's answer to a `DeviceQuery`.
    #[derive(Debug, Clone, PartialEq)]
    pub enum DeviceAnswer {
        0 Ok { output: String }
        1 Err { message: String }
    }
}

ffi_enum! {
    /// A session message. An `Assistant` entry's `tools` are the tool results
    /// of the turn it ends; its `content` is empty when the turn had no text.
    /// `memory_score` is Jev's score for the turn, on its last assistant entry,
    /// `reasoning` is the model's reasoning over the whole turn, and `model`
    /// the model that answered it, empty when not recorded.
    /// A `User` entry's `auto` is what Jev picked for it, when it did.
    /// `Scheduled` stands in for the prompt a routine woke the agent with;
    /// `label` is the routine's name, empty when it has none.
    /// `Approval` ends a session that stopped to ask before a tool call, so
    /// the phone can show the card again; `query_id` is the call to answer.
    #[derive(Debug, Clone, PartialEq)]
    pub enum HistoryEntry {
        0 User { content: String, timestamp: i64, auto: Option<AutoPick> }
        1 Assistant { content: String, timestamp: i64, tools: Vec<HistoryTool>, memory_score: Option<f64>, reasoning: String, model: String }
        2 Scheduled { label: String, timestamp: i64 }
        3 Approval { query_id: String, approval: Approval }
    }
}

ffi_structs! {
    /// A tool result kept in session history, so the client can rebuild its card.
    pub struct HistoryTool {
        pub name: String,
        pub call_id: String,
        /// The tool output, cut to at most 16 KiB.
        pub output: String,
        pub success: bool,
        /// The message to load `output` by with `GetToolOutput`, when it was
        /// left out.
        #[serde(default)]
        pub message: Option<i64>,
    }

    /// A conversation starter: `title` goes on a chip, `prompt` is sent when tapped.
    pub struct PromptSuggestion {
        pub title: String,
        pub prompt: String,
    }

    /// Starters for the empty chat. `personal` is false for the fixed fallback
    /// sent when the model failed, which is not worth keeping.
    pub struct PromptSuggestions {
        pub suggestions: Vec<PromptSuggestion>,
        pub personal: bool,
    }

    /// Tokens spent on one model call.
    #[derive(Default)]
    pub struct Usage {
        pub prompt_tokens: u32,
        pub completion_tokens: u32,
        pub total_tokens: u32,
        pub cache_read_tokens: u32,
        pub cache_creation_tokens: u32,
    }

    /// One entry of a run's event stream, numbered from 1.
    pub struct Event {
        pub seq: i64,
        pub event: RunEvent,
    }

    /// What the caller picked for one chat; `None` follows Settings.
    #[derive(Default, Eq)]
    pub struct ChatPick {
        /// A model id as `ModelSetting::model` names it.
        pub model: Option<String>,
        pub thinking: Option<ReasoningLevel>,
    }

    /// The commands of a chat that still run after their tool call, for
    /// `WatchCommands`: their command lines, cut short, oldest first.
    pub struct RunningCommands {
        pub commands: Vec<String>,
    }

    pub struct Run {
        pub id: String,
        pub session_id: String,
        pub status: String,
        /// The routine's label when a routine started this run, empty when it has none.
        #[serde(default)]
        pub scheduled: Option<String>,
    }

    pub struct Session {
        pub id: String,
        pub title: String,
        pub pinned: bool,
        /// When its turns last changed, in milliseconds since the Unix epoch. A
        /// phone holding a copy from then has nothing to fetch.
        pub updated_at: i64,
        /// The custom bot this session belongs to, when it is a bot chat.
        #[serde(default)]
        pub bot_id: Option<String>,
        /// Closed by the caller: left out of the lists until restored.
        /// `false` from a server before archiving.
        #[serde(default)]
        pub archived: bool,
        /// Thingy replied since the caller last read it.
        #[serde(default)]
        pub unread: bool,
        /// Who the chat was copied from, a saved name or a share code.
        #[serde(default)]
        pub shared_from: Option<String>,
        /// The copy was long: the assistant started with only its newest part, and
        /// reads the rest when it needs it.
        #[serde(default)]
        pub newest_only: bool,
        /// Its place among the caller's pinned chats, lowest first, when `pinned`.
        #[serde(default)]
        pub pin_order: Option<i64>,
    }

    /// A shared copy of a session. Sharing was removed; released apps still read it.
    pub struct SharedLink {
        pub token: String,
        pub url: String,
        pub title: String,
        /// When the copy was made, in milliseconds since the Unix epoch.
        pub shared_at: i64,
    }

    /// The newest message update and the number still present after deletions.
    pub struct TurnRevision {
        pub id: i64,
        pub update_id: i64,
        pub count: i64,
    }

    pub struct SyncedTurn {
        pub revision: TurnRevision,
        /// Absent only for a revision the client already has.
        pub entries: Option<Vec<HistoryEntry>>,
        /// It came with a chat that another person shared: the caller did not send
        /// it, so it cannot be sent again or edited. `HistoryEntry` cannot say so,
        /// as its variants never gain a field.
        #[serde(default)]
        pub copied: bool,
        /// As `TurnInfo::read_shared`.
        #[serde(default)]
        pub read_shared: bool,
    }

    pub struct SessionPage {
        pub turns: Vec<SyncedTurn>,
        pub more: bool,
    }

    /// What a shared link shows: the session's messages as they were shared.
    pub struct SharedSession {
        pub title: String,
        /// In milliseconds since the Unix epoch.
        pub shared_at: i64,
        pub entries: Vec<HistoryEntry>,
    }

    /// A session whose messages hold the searched words.
    pub struct SessionMatch {
        pub session: Session,
        /// The words around the latest match, cut short with `...`.
        pub snippet: String,
        /// Whether the user wrote the matching message, rather than Thingy.
        pub from_user: bool,
    }
}

ffi_enum! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ChatKind {
        0 Session {}
        1 Group {}
    }
}

ffi_structs! {
    /// A chat as `GetUpdates` sends it.
    pub struct ChatInfo {
        pub id: Uuid,
        pub kind: ChatKind,
        /// A session's title or a group's name.
        pub title: String,
        /// Pinned to the top of the caller's list.
        pub pinned: bool,
        /// A group's members, oldest first; empty for a session.
        pub members: Vec<GroupMember>,
        /// Thingy may use the caller's apps in this group when others ask.
        pub apps_shared: bool,
        /// The custom bot this chat belongs to, when it is a bot chat.
        #[serde(default)]
        pub bot_id: Option<String>,
        /// Closed by the caller: left out of the lists until restored.
        #[serde(default)]
        pub archived: bool,
        /// Thingy replied since the caller last read it.
        #[serde(default)]
        pub unread: bool,
        /// Who the chat was copied from, as `Session::shared_from`.
        #[serde(default)]
        pub shared_from: Option<String>,
        /// As `Session::newest_only`.
        #[serde(default)]
        pub newest_only: bool,
        /// As `Session::pin_order`.
        #[serde(default)]
        pub pin_order: Option<i64>,
    }

    /// One step of a chat: a message, a tool call, an approval card.
    pub struct ChatMessage {
        /// Grows with each message on the server, across chats.
        pub id: i64,
        /// The message that opened its turn, its own id for that one. `None` in
        /// groups.
        pub turn_id: Option<i64>,
        /// In milliseconds since the Unix epoch.
        pub timestamp: i64,
        pub body: MessageBody,
        /// As `SyncedTurn::copied`.
        #[serde(default)]
        pub copied: bool,
        /// A webhook posted it, with no run.
        #[serde(default)]
        pub posted: bool,
        /// `@` picks attached to this message, in order; empty on non-user messages or older servers.
        #[serde(default)]
        pub mentions: Vec<Mention>,
    }

    /// What a turn ran with. It sits on the message that opened the turn and
    /// changes as the turn goes on, which sends that message again.
    pub struct TurnInfo {
        /// The model that answered, empty when not recorded.
        pub model: String,
        /// What Jev picked, when it did.
        pub auto: Option<AutoPick>,
        /// The model's reasoning over the whole turn.
        pub reasoning: String,
        pub memory_score: Option<f64>,
        /// The same reasoning in pieces, each where the model thought it
        /// among the turn's messages. Empty for a turn saved before the
        /// server kept them; `reasoning` then has it all.
        #[serde(default)]
        pub thoughts: Vec<TurnThought>,
        /// The turn read a chat that another person shared, or an earlier turn
        /// of this chat did: its reply can hold what that person wrote. Not
        /// said of the turns of a chat that is itself shared, see
        /// `ChatInfo::shared_from`.
        #[serde(default)]
        pub read_shared: bool,
    }

    /// A piece of a turn's reasoning and where it goes.
    pub struct TurnThought {
        /// The id of the turn's message it comes right before, 0 when it
        /// comes after all of them.
        pub before: i64,
        pub text: String,
    }
}

ffi_enum! {
    /// `User` and `Scheduled` open a turn and carry it. `Member` and `Thingy`
    /// are group messages; `you` marks the caller's own. `ToolStep` stands for
    /// `Tool` in a slim `GetUpdates`: `label` is what the call showed while it
    /// ran, `arguments` its arguments as JSON with secrets blanked and long
    /// values cut, both empty when not kept, and `output` is `None` when it
    /// was left out, to load with `GetToolOutput`.
    #[derive(Debug, Clone, PartialEq)]
    pub enum MessageBody {
        0 User { content: String, images: Vec<ImageRef>, turn: TurnInfo }
        1 Scheduled { label: String, turn: TurnInfo }
        2 Assistant { content: String }
        3 Tool { call_id: String, name: String, output: String, success: bool }
        4 Approval { query_id: String, approval: Approval }
        5 Member { name: String, you: bool, content: String, images: Vec<ImageRef> }
        6 Thingy { content: String }
        7 ToolStep { call_id: String, name: String, success: bool, label: String, arguments: String, output: Option<String> }
    }
}

ffi_enum! {
    /// One entry of the caller's log. A message that changes comes again
    /// under a newer id; `Deleted` and `ChatDeleted` tell the client to drop
    /// its copy.
    #[derive(Debug, Clone, PartialEq)]
    pub enum Update {
        0 Message { update_id: i64, chat_id: Uuid, message: ChatMessage }
        1 Deleted { update_id: i64, chat_id: Uuid, message_id: i64 }
        2 Chat { update_id: i64, chat: ChatInfo }
        3 ChatDeleted { update_id: i64, chat_id: Uuid }
    }
}

ffi_structs! {
    /// A page of the caller's updates.
    pub struct UpdatePage {
        pub updates: Vec<Update>,
        /// The update id to send as `after` next.
        pub last: i64,
        /// More updates follow; call again.
        pub more: bool,
        /// The server no longer has every update after `after`: drop every
        /// chat and start over from `updates`.
        pub reset: bool,
    }

    /// A message the server pushes to the user's open notification streams.
    pub struct Notice {
        pub title: String,
        pub body: String,
        /// The chat or group the notice is about. On a computer it may instead
        /// be an `AgentNoticeKey`, for a coding-agent notice.
        pub session_id: String,
        /// Slug of an app that lost its login; tapping the notice opens Apps.
        pub app: Option<String>,
        /// A tool call waiting for the user's OK, answered from the notice.
        pub approval: Option<PendingApproval>,
        /// Nothing to show: `session_id` changed on the server, or the chat list
        /// did when it is empty, so the phone refreshes its copy.
        pub changed: bool,
        /// `session_id` is a group's id. Defaults so a phone from before groups
        /// still decodes notices.
        #[serde(default)]
        pub group: bool,
        /// The turn is waiting on the user's input, such as a secret or a
        /// choice. Defaults so apps from before it still decode notices.
        #[serde(default)]
        pub waiting: bool,
    }
}

impl Notice {
    /// A background question that stopped waiting, answered on some device
    /// or withdrawn: `session_id` is its chat, and `approval` names it, to
    /// clear its card. Such a notice also has `changed` set and no title,
    /// so apps from before it only refresh the chat.
    pub fn resolved(session_id: String, question: PendingApproval) -> Self {
        Self {
            title: String::new(),
            body: String::new(),
            session_id,
            app: None,
            approval: Some(question),
            changed: true,
            group: false,
            waiting: false,
        }
    }

    /// The `query_id` of the question this notice says stopped waiting, or
    /// `None` for any other notice.
    pub fn resolved_question(&self) -> Option<&str> {
        match &self.approval {
            Some(question) if self.changed && !self.group => Some(&question.query_id),
            _ => None,
        }
    }
}
