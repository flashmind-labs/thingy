//! Skills: how a user wants a recurring task done, learned from their chats.

use crate::{
    account::user::User,
    protocol::{AgentAction, AgentName},
};
use crate::{
    account::user::UserKey,
    agent::shared_chat::{Results, is_quote, learning_note},
    memory::memories::clip,
    memory::starters::Generator,
    store::{NewSkill, SkillPatch, SkillRow, Store},
};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use flashmind::core::{ConversationEntry, EntryKind};
use serde::Deserialize;
use std::fmt::Write;
use uuid::Uuid;

/// A chat is reviewed after this many turns since its last review.
pub const REVIEW_TURNS: i32 = 8;

/// A turn that made this many tool calls is reviewed straight away.
pub const REVIEW_TOOL_CALLS: usize = 15;

pub const NAME_MAX: usize = 60;
pub const DESCRIPTION_MAX: usize = 200;
pub const BODY_MAX: usize = 6000;

/// The skills the context describes. The rest it only names, and the `skill` tool's `list`
/// tells when they apply.
const DESCRIBED_MAX: usize = 30;

/// The most of the transcript a review reads, from its end.
const TRANSCRIPT_MAX: usize = 40_000;

/// How much of each tool call's arguments and result a review reads.
const TOOL_CLIP: usize = 400;

/// Starts the context's skill list, so a chat can tell whether it carries the current one.
pub const INDEX_HEADER: &str =
    "Skills you can load on demand with `skill` view before doing a task one covers:";

/// A Thingy-controlled built-in skill hardcoded in the server. Built-in skills
/// cannot be edited, disabled or removed by users or learned skill reviews.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinSkill {
    pub name: &'static str,
    pub description: &'static str,
    pub body: &'static str,
    pub listing: Listing,
}

/// Where the model learns that a built-in skill exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listing {
    /// In the context's skill list, on every device.
    Everywhere,
    /// In the list only when the user is on their computer in a live typed chat.
    Desktop,
    /// Not in the list: the system prompt names it where it applies.
    Named,
}

/// OpenUI native interface blocks (dashboards, maps, photo cards, charts, tables, forms).
pub const BUILTIN_OPENUI: BuiltinSkill = BuiltinSkill {
    name: "openui",
    description: "Draw interactive native UI blocks in the desktop app: dashboards, maps with pins, photo cards, charts, tables, filters, and forms",
    body: include_str!("../../prompts/interface-blocks.md"),
    listing: Listing::Desktop,
};

/// Dashboards saved as web pages, for what OpenUI cannot draw.
pub const BUILTIN_WEB_DASHBOARD: BuiltinSkill = BuiltinSkill {
    name: "web-dashboard",
    description: "Build a saved dashboard as a web page (HTML, CSS and JS), when the user asks for one or OpenUI cannot draw it",
    body: include_str!("../../prompts/web-dashboard.md"),
    listing: Listing::Desktop,
};

/// Teaching a topic step by step.
pub const BUILTIN_TEACH_ME: BuiltinSkill = BuiltinSkill {
    name: "teach-me",
    description: "Teach a topic step by step and check understanding, only when the user asks to be taught or to study it, not for a plain question",
    body: include_str!("../../prompts/teach-me.md"),
    listing: Listing::Everywhere,
};

/// How to draw an `svg` block well, named by the prompt's part on inline visuals.
pub const BUILTIN_DRAWINGS: BuiltinSkill = BuiltinSkill {
    name: "drawings",
    description: "The colors, sizes and layout of a 2D SVG drawing in a reply, with a worked example",
    body: include_str!("../../prompts/skills/drawings.md"),
    listing: Listing::Named,
};

/// The format of a `3d` block, named by the prompt's part on inline visuals.
pub const BUILTIN_3D_SCENES: BuiltinSkill = BuiltinSkill {
    name: "3d-scenes",
    description: "The format of an interactive 3D scene drawn in a reply, with staged motion, 3D models and real datasets",
    body: include_str!("../../prompts/skills/3d-scenes.md"),
    listing: Listing::Named,
};

/// Setting up webhooks, app triggers and the public domain, named by the prompt's webhook part.
pub const BUILTIN_WEBHOOK_SETUP: BuiltinSkill = BuiltinSkill {
    name: "webhook-setup",
    description: "Set up inbound webhooks, app triggers and the server's public domain",
    body: include_str!("../../prompts/skills/webhook-setup.md"),
    listing: Listing::Named,
};

/// Setting up an event listener, named by the prompt's part on listeners.
pub const BUILTIN_LISTENER_SETUP: BuiltinSkill = BuiltinSkill {
    name: "listener-setup",
    description: "Keep a connection open to an outside event stream (HTTP, WebSocket, MQTT or a Tractive pet tracker) that starts a routine",
    body: include_str!("../../prompts/skills/listener-setup.md"),
    listing: Listing::Named,
};

/// What to do when macOS denies a command, named by the prompt's part on commands.
pub const BUILTIN_MAC_PERMISSIONS: BuiltinSkill = BuiltinSkill {
    name: "mac-permissions",
    description: "What to tell the user when macOS denies a command a file, a folder or an app",
    body: include_str!("../../prompts/skills/mac-permissions.md"),
    listing: Listing::Named,
};

/// Writing, deploying and repairing an MCP server, named by the prompt's part on deploying one.
pub const BUILTIN_BUILD_MCP: BuiltinSkill = BuiltinSkill {
    name: "build-mcp",
    description: "Write, deploy and repair an MCP server of the user's own, for a service that has none",
    body: include_str!("../../prompts/skills/build-mcp.md"),
    listing: Listing::Named,
};

/// Every Thingy-controlled built-in skill, in listing order.
pub const BUILTINS: &[BuiltinSkill] = &[
    BUILTIN_OPENUI,
    BUILTIN_WEB_DASHBOARD,
    BUILTIN_TEACH_ME,
    BUILTIN_DRAWINGS,
    BUILTIN_3D_SCENES,
    BUILTIN_WEBHOOK_SETUP,
    BUILTIN_LISTENER_SETUP,
    BUILTIN_MAC_PERMISSIONS,
    BUILTIN_BUILD_MCP,
];

/// Looks up a built-in skill by name (case-insensitive).
pub fn builtin(name: &str) -> Option<&'static BuiltinSkill> {
    let name = name.trim();
    BUILTINS
        .iter()
        .find(|skill| skill.name.eq_ignore_ascii_case(name))
}

const REVIEW_SYSTEM: &str = include_str!("../../prompts/skill_review.md");

/// The skill list for the context: built-in skills first, then the user's
/// enabled skills (most recently used first), each named and the first `DESCRIBED_MAX`
/// described; `None` when empty.
pub fn index(header: &str, skills: &[SkillRow], include_desktop_builtins: bool) -> Option<String> {
    let mut text = String::from(header);
    let mut any = false;

    for skill in BUILTINS.iter().filter(|skill| match skill.listing {
        Listing::Everywhere => true,
        Listing::Desktop => include_desktop_builtins,
        Listing::Named => false,
    }) {
        let _ = write!(text, "\n- {}: {}", skill.name, skill.description);
        any = true;
    }

    let mut named = Vec::new();

    for (at, skill) in own(skills).enumerate() {
        if at < DESCRIBED_MAX {
            let _ = write!(text, "\n- {}: {}", skill.name, skill.description);
        } else {
            named.push(skill.name.as_str());
        }

        any = true;
    }

    if !named.is_empty() {
        let _ = write!(
            text,
            "\nMore skills, by name only; `skill` list says when each applies: {}",
            named.join(", ")
        );
    }

    any.then_some(text)
}

/// The user's enabled skills; a built-in one wins over theirs of the same name.
fn own(skills: &[SkillRow]) -> impl Iterator<Item = &SkillRow> {
    skills
        .iter()
        .filter(|skill| skill.enabled && builtin(&skill.name).is_none())
}

/// Every enabled skill of the user with when it applies; `None` without any.
pub fn list(skills: &[SkillRow]) -> Option<String> {
    let lines: Vec<String> = own(skills)
        .map(|skill| format!("- {}: {}", skill.name, skill.description))
        .collect();

    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The turns of a chat after `since`, all without it, written out; keeps the end when long.
/// `entries` is the whole chat, as what a turn read before `since` counts for the rest of it.
pub fn transcript<'a>(
    entries: impl IntoIterator<Item = &'a ConversationEntry>,
    since: Option<DateTime<Utc>>,
) -> String {
    let mut text = String::new();
    let mut results = Results::default();

    for entry in entries.into_iter().filter(|entry| !is_quote(entry)) {
        let learned = match &entry.kind {
            EntryKind::User { .. } => {
                results.turn_opens();
                ""
            }
            EntryKind::Tool { output, .. } => results.learnable(output),
            _ => "",
        };

        if since.is_some_and(|since| entry.timestamp <= since) {
            continue;
        }

        match &entry.kind {
            EntryKind::User { content, .. } => {
                let _ = write!(text, "\n\nUser: {content}");
            }
            EntryKind::Assistant {
                content,
                tool_calls,
                ..
            } => {
                if !content.is_empty() {
                    let _ = write!(text, "\n\nThingy: {content}");
                }

                for call in tool_calls.iter().flatten() {
                    let arguments = clip(&call.arguments.to_string(), TOOL_CLIP);
                    let _ = write!(text, "\n[call {} {arguments}]", call.name);
                }
            }
            EntryKind::Tool { .. } => {
                let _ = write!(text, "\n[result {}]", clip(learned, TOOL_CLIP));
            }
            EntryKind::SystemPrompt(_) | EntryKind::Developer { .. } => {}
        }
    }

    tail(text.trim(), TRANSCRIPT_MAX)
}

/// The last `max` bytes of `text`, at a character boundary.
fn tail(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }

    let start = text.ceil_char_boundary(text.len() - max);
    format!("[earlier turns left out]\n{}", &text[start..])
}

pub fn tool_calls<'a>(entries: impl IntoIterator<Item = &'a ConversationEntry>) -> usize {
    entries
        .into_iter()
        .map(|entry| match &entry.kind {
            EntryKind::Assistant {
                tool_calls: Some(calls),
                ..
            } => calls.len(),
            _ => 0,
        })
        .sum()
}

fn review_prompt(skills: &[SkillRow], transcript: &str) -> String {
    let mut text = String::new();

    if skills.is_empty() {
        text.push_str("Existing skills: none.\n");
    } else {
        text.push_str("Existing skills:\n");

        for skill in skills {
            let paused = if skill.enabled { "" } else { " (paused)" };
            let _ = write!(
                text,
                "\n## {}{paused}\n{}\n\n{}\n",
                skill.name, skill.description, skill.body
            );
        }
    }

    let _ = write!(text, "\nConversation:\n{transcript}\n");
    text
}

/// A change the review asks for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum SkillOp {
    Create {
        name: String,
        description: String,
        body: String,
    },
    /// Rewrites the existing skill `name`.
    Update {
        name: String,
        #[serde(default)]
        description: Option<String>,
        body: String,
    },
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    changes: Vec<SkillOp>,
}

/// Reads the review's JSON answer, which may sit in a code fence.
pub fn parse_ops(answer: &str) -> Result<Vec<SkillOp>> {
    let start = answer.find('{').context("no JSON in the skill review")?;
    let end = answer.rfind('}').context("no JSON in the skill review")?;
    let json = answer
        .get(start..=end)
        .context("no JSON in the skill review")?;
    let parsed: Answer = serde_json::from_str(json).context("unreadable skill review")?;
    Ok(parsed.changes)
}

/// Whether the text fits a skill's limits.
pub fn valid(name: &str, description: &str, body: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name.chars().count() <= NAME_MAX
        && !description.trim().is_empty()
        && description.chars().count() <= DESCRIPTION_MAX
        && !body.trim().is_empty()
        && body.len() <= BODY_MAX
}

/// What a review changed, for the log.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reviewed {
    pub created: Vec<String>,
    pub updated: Vec<String>,
}

impl Reviewed {
    /// Keeps each skill `agent` wrote after reading `chat`.
    pub(crate) async fn note(&self, user: &User, agent: AgentName, chat: Uuid) {
        let created = self.created.iter().map(|n| (AgentAction::SkillCreated, n));
        let updated = self.updated.iter().map(|n| (AgentAction::SkillUpdated, n));

        for (action, name) in created.chain(updated) {
            user.note(agent, action, Some(chat), Some(name)).await;
        }
    }
}

/// Reviews `transcript` for `owner` and applies what it asks for. `shared_from` is who shared
/// the chat, when another person did.
pub async fn review(
    store: &Store,
    generator: Generator<'_>,
    owner: &UserKey,
    transcript: &str,
    shared_from: Option<&str>,
) -> Result<Reviewed> {
    if transcript.is_empty() {
        return Ok(Reviewed::default());
    }

    let skills = store.visible_skills(owner).await?;
    let system = match shared_from {
        Some(from) => format!("{REVIEW_SYSTEM}\n\n{}", learning_note(from)),
        None => REVIEW_SYSTEM.to_owned(),
    };
    let answer = generator
        .text_up_to(&system, review_prompt(&skills, transcript), 6000)
        .await?;
    let mut reviewed = Reviewed::default();

    for op in parse_ops(&answer)?.into_iter().take(2) {
        match op {
            SkillOp::Create {
                name,
                description,
                body,
            } => {
                if builtin(&name).is_some() || !valid(&name, &description, &body) {
                    continue;
                }

                let skill = NewSkill {
                    name: name.trim(),
                    description: description.trim(),
                    body: body.trim(),
                    by_user: false,
                };
                if store.create_skill(owner, skill).await?.is_some() {
                    reviewed.created.push(name);
                }
            }
            SkillOp::Update {
                name,
                description,
                body,
            } => {
                if builtin(&name).is_some() {
                    continue;
                }

                let Some(skill) = skills
                    .iter()
                    .find(|skill| skill.name.eq_ignore_ascii_case(name.trim()))
                else {
                    continue;
                };
                let description = description.as_deref().map(str::trim);
                if !valid(
                    &skill.name,
                    description.unwrap_or(&skill.description),
                    &body,
                ) {
                    continue;
                }
                let patch = SkillPatch {
                    description,
                    body: Some(body.trim()),
                    ..SkillPatch::default()
                };

                if store
                    .learn_skill_change(owner, skill.id, patch)
                    .await?
                    .is_some()
                {
                    reviewed.updated.push(skill.name.clone());
                }
            }
        }
    }

    Ok(reviewed)
}
