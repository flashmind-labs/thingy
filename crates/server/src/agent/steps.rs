//! A session's turns as the apps see them.

use crate::{
    protocol::{AutoPick, HistoryEntry, HistoryTool},
    routines::cron,
    routines::wake,
    store::{Step, StepBody, StepThought, StoredBody, StoredMessage, TurnRecord},
    tools::{self, media::ModelUsed},
};
use chrono::{DateTime, Utc};
use flashmind::{
    core::{ConversationEntry, EntryKind},
    types::ToolCall,
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    mem,
};

/// Tool outputs are cut to this many bytes.
pub const MAX_TOOL_OUTPUT: usize = 16 * 1024;
/// Tool call arguments are cut to this many bytes.
pub const MAX_TOOL_ARGUMENTS: usize = 8 * 1024;
/// A turn keeps the last this many bytes of its reasoning.
pub const MAX_REASONING: usize = 16 * 1024;

/// What each turn ran with, by the millisecond time of its opening message.
pub type TurnsByTime = HashMap<i64, TurnRecord>;

/// What a run knew of its tool calls that the conversation does not keep, by call id.
#[derive(Debug, Default)]
pub struct CallNotes {
    pub failed: HashSet<String>,
    /// What each call showed while it ran, such as "Recalling memories".
    pub descriptions: HashMap<String, String>,
    /// The calls each `js` call's script made, by its id: shown as calls of the turn.
    pub scripted: HashMap<String, Vec<Scripted>>,
    /// The model each media call ran on, by call id.
    pub(crate) models: HashMap<String, ModelUsed>,
}

/// A call a script made, which the conversation does not hold.
#[derive(Debug, Clone)]
pub struct Scripted {
    pub call: ToolCall,
    pub output: String,
}

/// The steps of some entries.
#[derive(Debug, Default, PartialEq)]
pub struct Steps {
    pub steps: Vec<Step>,
    /// Reasoning before the first opener, carried on to a turn saved earlier.
    pub carried_reasoning: String,
    /// The reasoning again in pieces, each where the model thought it.
    pub thoughts: Vec<StepThought>,
}

/// The steps of `entries` from `since` on; earlier entries only name the tools their calls ran.
pub fn steps(
    entries: &[ConversationEntry],
    since: Option<DateTime<Utc>>,
    calls: &CallNotes,
    turns: &TurnsByTime,
) -> Steps {
    let mut out = Steps::default();
    let mut names: HashMap<&str, &str> = HashMap::new();
    let mut arguments: HashMap<&str, &serde_json::Value> = HashMap::new();
    // A routine's or an event's label, from the context saved just before
    // its message.
    let mut scheduled = None;
    // Where the open turn's record is in `out.steps`.
    let mut opener: Option<usize> = None;
    let mut reasoning = String::new();
    // Reasoning not yet placed: it goes before the next step.
    let mut thought = String::new();

    for entry in entries {
        if let EntryKind::Assistant {
            tool_calls: Some(calls),
            ..
        } = &entry.kind
        {
            for call in calls {
                names.insert(&call.id, &call.name);
                arguments.insert(&call.id, &call.arguments);
            }
        }
        if since.is_some_and(|since| entry.timestamp < since) || entry.is_summary() {
            continue;
        }

        let sent_at = entry.timestamp;

        match &entry.kind {
            EntryKind::User { content, .. } => {
                place(&mut out, &mut thought);
                finish(&mut out, opener, &mut reasoning);
                let turn = turns
                    .get(&sent_at.timestamp_millis())
                    .cloned()
                    .unwrap_or_default();
                let label = scheduled
                    .take()
                    .or_else(|| cron::legacy_scheduled_label(content));
                let body = match label {
                    Some(label) => StepBody::Scheduled {
                        label: label.to_owned(),
                        turn,
                    },
                    None => StepBody::User {
                        content: content.clone(),
                        turn,
                    },
                };
                opener = Some(out.steps.len());
                out.steps.push(Step { sent_at, body });
            }
            EntryKind::Assistant {
                content,
                reasoning: said,
                ..
            } => {
                if let Some(said) = said.as_deref().map(str::trim)
                    && !said.is_empty()
                {
                    if !reasoning.is_empty() {
                        reasoning.push_str("\n\n");
                    }

                    reasoning.push_str(said);

                    if !thought.is_empty() {
                        thought.push_str("\n\n");
                    }

                    thought.push_str(said);
                }

                if !content.is_empty() {
                    place(&mut out, &mut thought);
                    out.steps.push(Step {
                        sent_at,
                        body: StepBody::Assistant {
                            content: content.clone(),
                        },
                    });
                }
            }
            EntryKind::Tool {
                call_id, output, ..
            } => {
                place(&mut out, &mut thought);
                let raw_name = names.get(call_id.as_str()).copied().unwrap_or_default();
                let (projected_name, projected_args) = project_tool_for_apps(
                    raw_name,
                    arguments.get(call_id.as_str()).copied(),
                    calls.models.get(call_id),
                );
                out.steps.push(Step {
                    sent_at,
                    body: StepBody::Tool {
                        name: projected_name,
                        call_id: call_id.clone(),
                        output: cap(output, MAX_TOOL_OUTPUT),
                        success: !calls.failed.contains(call_id),
                        description: calls.descriptions.get(call_id).cloned().unwrap_or_default(),
                        arguments: projected_args,
                    },
                });

                for Scripted { call, output } in calls.scripted.get(call_id).into_iter().flatten() {
                    let (script_name, script_args) = project_tool_for_apps(
                        &call.name,
                        Some(&call.arguments),
                        calls.models.get(&call.id),
                    );
                    out.steps.push(Step {
                        sent_at,
                        body: StepBody::Tool {
                            name: script_name,
                            call_id: call.id.clone(),
                            output: cap(output, MAX_TOOL_OUTPUT),
                            success: !calls.failed.contains(&call.id),
                            description: calls
                                .descriptions
                                .get(&call.id)
                                .cloned()
                                .unwrap_or_default(),
                            arguments: script_args,
                        },
                    });
                }
            }
            EntryKind::Developer { content, .. } => {
                scheduled = cron::scheduled_label(content).or_else(|| wake::woken_label(content));
            }
            _ => {}
        }
    }

    place(&mut out, &mut thought);
    finish(&mut out, opener, &mut reasoning);
    out
}

/// Places the reasoning gathered so far before the next step.
fn place(out: &mut Steps, thought: &mut String) {
    if thought.is_empty() {
        return;
    }

    out.thoughts.push(StepThought {
        at: out.steps.len(),
        text: cap_tail(&mem::take(thought), MAX_REASONING),
    });
}

/// Tools whose results the apps show as what Thingy sent.
const SENT_TOOLS: &[&str] = &[
    tools::SEND_IMAGE,
    tools::files::NAME,
    tools::file::NAME,
    tools::media::IMAGE,
    tools::media::EDIT,
    tools::media::VIDEO,
    tools::media::AUDIO,
    // A tool the server no longer has, still in older chats.
    "3d_gen",
];

/// Projects `image_edit` steps to `image_gen` with normalized `images` in saved arguments so
/// released apps keep drawing generated picture cards and Image Studio lineage. A media call's
/// arguments also say which model `used` it.
pub(crate) fn project_tool_for_apps(
    name: &str,
    arguments: Option<&Value>,
    used: Option<&ModelUsed>,
) -> (String, String) {
    let edit = name == tools::media::EDIT;
    let shown = arguments.map(|args| {
        let args = match edit {
            true => normalize_image_edit_arguments(args),
            false => args.clone(),
        };
        let args = match used {
            Some(used) => used.name_in(&args),
            None => args,
        };
        cap(&args.to_string(), MAX_TOOL_ARGUMENTS)
    });
    let name = if edit { tools::media::IMAGE } else { name };

    (name.to_owned(), shown.unwrap_or_default())
}

pub(crate) fn normalize_image_edit_arguments(args: &Value) -> Value {
    let Some(obj) = args.as_object() else {
        return args.clone();
    };
    if obj.contains_key("images") {
        return args.clone();
    }
    let Some(base) = obj.get("image") else {
        return args.clone();
    };
    let mut copy = obj.clone();
    let mut images = vec![base.clone()];
    if let Some(guide) = obj.get("guide_image").filter(|v| !v.is_null()) {
        images.push(guide.clone());
    }
    if let Some(reference) = obj.get("reference_image").filter(|v| !v.is_null()) {
        images.push(reference.clone());
    }
    copy.insert("images".to_owned(), Value::Array(images));
    Value::Object(copy)
}

fn sends(tool: &str) -> bool {
    SENT_TOOLS.contains(&tool) || tools::media::makes_files(tool)
}

/// The most characters of one argument the apps show, and one more, so that
/// they see it was cut.
const BRIEF_VALUE: usize = 301;
/// The same for arguments that are not a JSON object.
const BRIEF_TEXT: usize = 1201;

/// How much of a chat's tool calls to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Full,
    /// Without the outputs the chat does not draw.
    Slim,
}

impl From<bool> for Detail {
    fn from(slim: bool) -> Self {
        if slim { Self::Slim } else { Self::Full }
    }
}

/// Whether a call of `tool` labelled `label` reads the same without its
/// output. The apps read the label of a call saved without one off its output.
pub fn leaves_output(tool: &str, label: &str) -> bool {
    // The apps look for files in any 3D tool's result.
    let makes_3d = tool.ends_with("_3d") || tool.starts_with("meshy_");
    !(label.is_empty() || tools::drawn(tool) || sends(tool) || makes_3d)
}

/// `arguments` with secrets blanked and long values cut to what a step's
/// details show. Secrets go first, as half of one no longer looks like one.
pub fn brief_arguments(arguments: &str) -> String {
    if arguments.is_empty() {
        return String::new();
    }

    let brief = match serde_json::from_str(arguments) {
        Ok(fields @ Value::Object(_)) => thingy_report::blanked_json(fields).map(|fields| {
            match fields {
                Value::Object(fields) => fields
                    .into_iter()
                    .map(|(key, value)| (key, brief_value(value)))
                    .collect::<Value>(),
                other => other,
            }
            .to_string()
        }),
        _ => thingy_report::detail(arguments).map(|text| first_chars(&text, BRIEF_TEXT)),
    };
    brief.unwrap_or_else(|error| {
        log::warn!("a tool call's arguments were left out: {error}");
        String::new()
    })
}

/// `arguments` of a call that starts, as the chat shows them once it is saved.
pub fn started_arguments(arguments: &Value) -> String {
    brief_arguments(&cap(&arguments.to_string(), MAX_TOOL_ARGUMENTS))
}

fn brief_value(value: Value) -> Value {
    match value {
        // The apps show a value on one line, so its spaces go before the cut.
        Value::String(text) if text.len() > BRIEF_VALUE => {
            let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
            Value::String(first_chars(&line, BRIEF_VALUE))
        }
        // It stays a list, as a row names the first item.
        Value::Array(items) if is_long(&items) => {
            let mut left = BRIEF_VALUE;
            let mut kept = Vec::new();

            for item in items {
                if left == 0 {
                    kept.push(Value::String("…".to_owned()));
                    break;
                }

                let item = brief_value(item);
                left = left.saturating_sub(item.to_string().len());
                kept.push(item);
            }

            Value::Array(kept)
        }
        Value::Object(fields) if is_long(&fields) => {
            Value::String(first_chars(&Value::Object(fields).to_string(), BRIEF_VALUE))
        }
        value => value,
    }
}

fn is_long(value: &impl Serialize) -> bool {
    serde_json::to_string(value).is_ok_and(|text| text.len() > BRIEF_VALUE)
}

fn first_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// What a routine told the user: its `notify_user` text, else its last reply.
pub fn routine_reply(entries: &[ConversationEntry], since: Option<DateTime<Utc>>) -> Option<Step> {
    let turn: Vec<&ConversationEntry> = entries
        .iter()
        .filter(|entry| !since.is_some_and(|since| entry.timestamp < since) && !entry.is_summary())
        .collect();
    let said = |entry: &&ConversationEntry| match &entry.kind {
        EntryKind::Assistant { content, .. } if !content.trim().is_empty() => Some(Step {
            sent_at: entry.timestamp,
            body: StepBody::Assistant {
                content: content.clone(),
            },
        }),
        _ => None,
    };
    let notified = turn.iter().rposition(|entry| {
        matches!(&entry.kind, EntryKind::Assistant { tool_calls: Some(calls), .. }
            if calls.iter().any(|call| call.name == tools::NOTIFY_USER))
    });
    notified
        .and_then(|at| turn[at..].iter().find_map(said))
        .or_else(|| turn.iter().rev().find_map(said))
}

/// A routine's turn as the apps show it: its scheduled separator, [`routine_reply`] and the files it sent.
pub fn routine_notice(
    entries: &[ConversationEntry],
    since: Option<DateTime<Utc>>,
    steps: Steps,
) -> Steps {
    let opener = steps
        .steps
        .iter()
        .find(|step| matches!(step.body, StepBody::Scheduled { .. }))
        .cloned();
    let sent = steps.steps.into_iter().filter(|step| {
        matches!(&step.body, StepBody::Tool { name, success: true, .. }
            if sends(name))
    });
    let reply: Vec<Step> = routine_reply(entries, since)
        .into_iter()
        .chain(sent)
        .collect();
    let steps = if reply.is_empty() {
        Vec::new()
    } else {
        opener.into_iter().chain(reply).collect()
    };
    Steps {
        steps,
        carried_reasoning: String::new(),
        thoughts: Vec::new(),
    }
}

/// Gives the gathered reasoning to the turn at `opener`, or to the carried turn.
fn finish(out: &mut Steps, opener: Option<usize>, reasoning: &mut String) {
    let reasoning = cap_tail(&mem::take(reasoning), MAX_REASONING);

    match opener.and_then(|at| out.steps.get_mut(at)) {
        Some(Step {
            body: StepBody::User { turn, .. } | StepBody::Scheduled { turn, .. },
            ..
        }) => turn.reasoning = reasoning,
        _ => out.carried_reasoning = reasoning,
    }
}

/// The history old requests answer with; a turn with tools but no reply gets an empty one.
pub fn history(messages: &[StoredMessage], detail: Detail) -> Vec<HistoryEntry> {
    let mut history = Vec::new();
    let mut turn = Turn::default();

    for message in messages {
        let timestamp = message.timestamp();

        match &message.body {
            StoredBody::User { content, turn: run } => {
                turn.finish(&mut history);
                turn.start(run);
                history.push(HistoryEntry::User {
                    content: content.clone(),
                    timestamp,
                    auto: run.auto_thinking.map(|thinking| AutoPick {
                        model: run.model.clone(),
                        thinking,
                    }),
                });
            }
            StoredBody::Scheduled { label, turn: run } => {
                turn.finish(&mut history);
                turn.start(run);
                history.push(HistoryEntry::Scheduled {
                    label: label.clone(),
                    timestamp,
                });
            }
            StoredBody::Assistant { content } => {
                // A routine's notice stands outside any turn, so the turn
                // before keeps its own reply and tools.
                if message.turn_id.is_none() {
                    turn.finish(&mut history);
                }

                turn.last_reply = Some(history.len());
                history.push(HistoryEntry::Assistant {
                    content: content.clone(),
                    timestamp,
                    tools: Vec::new(),
                    memory_score: None,
                    reasoning: String::new(),
                    model: String::new(),
                });
            }
            StoredBody::Tool {
                call_id,
                name,
                output,
                success,
                description,
                ..
            } => {
                let left_out = detail == Detail::Slim && leaves_output(name, description);
                turn.last_tool = timestamp;
                turn.tools.push(HistoryTool {
                    name: name.clone(),
                    call_id: call_id.clone(),
                    output: if left_out {
                        String::new()
                    } else {
                        output.clone()
                    },
                    success: *success,
                    message: left_out.then_some(message.id),
                });
            }
            StoredBody::Approval { query_id, approval } => {
                turn.approvals.push(HistoryEntry::Approval {
                    query_id: query_id.clone(),
                    approval: approval.clone(),
                });
            }
            StoredBody::Member { .. } | StoredBody::Thingy { .. } => {}
        }
    }

    turn.finish(&mut history);
    history
}

#[derive(Default)]
struct Turn {
    tools: Vec<HistoryTool>,
    /// Index in the history of this turn's latest reply.
    last_reply: Option<usize>,
    last_tool: i64,
    record: TurnRecord,
    approvals: Vec<HistoryEntry>,
}

impl Turn {
    fn start(&mut self, record: &TurnRecord) {
        self.record = record.clone();
    }

    fn finish(&mut self, history: &mut Vec<HistoryEntry>) {
        let turn = mem::take(self);

        match turn.last_reply.and_then(|index| history.get_mut(index)) {
            Some(HistoryEntry::Assistant {
                tools,
                memory_score,
                reasoning,
                model,
                ..
            }) => {
                *tools = turn.tools;
                *model = turn.record.model;
                *memory_score = turn.record.memory_score;
                *reasoning = turn.record.reasoning;
            }
            _ if turn.tools.is_empty() => {}
            _ => history.push(HistoryEntry::Assistant {
                content: String::new(),
                timestamp: turn.last_tool,
                tools: turn.tools,
                memory_score: turn.record.memory_score,
                reasoning: turn.record.reasoning,
                model: turn.record.model,
            }),
        }

        history.extend(turn.approvals);
    }
}

/// The end of `text`, at most `max` bytes on a character boundary.
pub fn cap_tail(text: &str, max: usize) -> String {
    text[text.ceil_char_boundary(text.len().saturating_sub(max))..].to_owned()
}

/// `text` cut to at most `max` bytes on a character boundary.
pub fn cap(text: &str, max: usize) -> String {
    text[..text.floor_char_boundary(max)].to_owned()
}
