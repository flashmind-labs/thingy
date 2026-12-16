//! The memory keeper: a small agent that reads each finished turn and stores what it teaches as
//! separate, timestamped memories with two tools, `remember` and `forget`. Memory text is never logged.

use super::{Exchange, Hit, clip, days, local_hour, when::local_instant, write_actions};
use crate::{
    account::user::User,
    agent::subagents::Kind,
    protocol::MemorySource,
    store::{Fact, MemoryKind, Origin, Validity},
};
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use chrono::{NaiveDate, NaiveDateTime, Timelike};
use chrono_tz::Tz;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fmt::Write,
    sync::{Arc, Mutex},
    time::Duration,
};
use strum::VariantNames;

pub(crate) const INSTRUCTIONS: &str = "You keep the memory of Thingy, a personal assistant. After each finished turn you store everything in it worth recalling later, as small separate memories, using your tools.

You get: the local date and time the turn started and ended, the user's time zone, the turn (the user's messages, Thingy's reply, and \"Thingy did\": every step Thingy took in the user's apps, on the server or on their Mac, each led by its local time, with its result), and the known memories related to it, with their ids.

Store one memory per fact, with remember. Split compound statements: \"my sister Ana moved to Lisbon and starts at Google in March\" is three memories. Store:
- facts about the user and the people, pets, places and things in their life
- preferences, and how they want Thingy to behave
- plans, appointments and deadlines, with valid_until when they end
- events and experiences they mention
- decisions they made, and promises they or others made
- every action Thingy took for them and its outcome (email sent to whom about what, event booked, files moved, purchase made)
- information they looked up and then used
- what Thingy did on their Mac that matters later: apps and pages opened, messages typed and sent, settings changed, files moved; not each click or look

Read \"Thingy did\" as a log: fold repeated steps into one memory (\"Thingy moved 22 emails from Ana to Archive.\"), use a step's time for at, and store failures that matter (\"Thingy could not book the table at Sala; the site was down.\").

Skip only true noise: small talk, thanks, retries, and general knowledge they did not act on. When in doubt, store it: Thingy should be able to recall everything it did and everything it was told. Never store secrets: passwords, codes, tokens, full card or account numbers.

Rules:
- at is when it happened or was said, to the hour, in the user's local time. For something the user reports from the past (\"I met Ana yesterday at 6\"), use that time, not the turn's. Write every relative time as an absolute one.
- Store only what the user said or confirmed, what Thingy really did, or what Thingy found in the user's own data at their request. Never guesses, and never Thingy's suggestions as if they were the user's.
- Each memory is one short sentence, third person, self-contained, naming its subject (\"Ana, the user's sister, moved to Lisbon.\"), in the user's language.
- If a known memory already says it, store nothing. If the turn corrects or updates one, call remember with replaces set to its id and a short reason. If the user says something is no longer true or asks to forget it, call forget.
- Make as many tool calls as the turn needs, then stop. Store nothing if the turn teaches nothing.";

/// One keeper run; the time limit only stops a stuck model.
pub(crate) static KIND: Kind = Kind {
    name: "memory_keeper",
    instructions: INSTRUCTIONS,
    max_turns: None,
    max_tokens: None,
    time_limit: Some(Duration::from_secs(180)),
};

/// How much of the user's messages and of Thingy's reply the keeper reads.
const MAX_SIDE_CHARS: usize = 6000;
/// How much of each earlier turn it reads, only to resolve "she" or "that place".
const MAX_EARLIER_CHARS: usize = 600;

pub(crate) const REMEMBER: &str = "remember";
pub(crate) const FORGET: &str = "forget";

/// What the keeper reads: the turn's times and zone, the related memories and the turn.
pub(crate) fn task(exchange: &Exchange, known: &[Hit]) -> String {
    let zone = exchange.zone;
    let local = |at: chrono::DateTime<chrono::Utc>| {
        at.with_timezone(&zone)
            .format("%A %Y-%m-%d %H:%M")
            .to_string()
    };
    let mut text = String::new();
    let _ = writeln!(text, "Turn started: {}", local(exchange.started));
    let _ = writeln!(text, "Turn ended: {}", local(exchange.ended));
    let _ = writeln!(text, "User's time zone: {}", zone.name());
    let _ = writeln!(text, "\nKnown memories related to the turn:");

    if known.is_empty() {
        let _ = writeln!(text, "(none)");
    }

    for hit in known {
        let _ = writeln!(
            text,
            "- {} [{}, at {}]{}: {}",
            hit.id,
            hit.kind,
            local_hour(hit.at, zone),
            days(&hit.valid),
            hit.content
        );
    }

    if !exchange.earlier.is_empty() {
        let _ = writeln!(
            text,
            "\nEarlier in the chat, only to explain the turn (already read):"
        );

        for turn in &exchange.earlier {
            let _ = writeln!(text, "User: {}", clip(&turn.message, MAX_EARLIER_CHARS));
            let _ = writeln!(text, "Thingy: {}", clip(&turn.reply, MAX_EARLIER_CHARS));
        }
    }

    let latest = &exchange.latest;
    let _ = writeln!(
        text,
        "\nThe turn:\nUser: {}",
        clip(&latest.message, MAX_SIDE_CHARS)
    );
    let _ = write!(text, "Thingy: {}", clip(&latest.reply, MAX_SIDE_CHARS));
    let did = if latest.did.is_empty() {
        &latest.actions
    } else {
        &latest.did
    };
    let _ = write_actions(&mut text, did);
    text.push('\n');
    text
}

/// What one run may touch and what it did, shared by its two tools.
struct Ledger {
    user: Arc<User>,
    zone: Tz,
    /// The chat the turn was in, the origin of every memory it stores.
    session_id: String,
    /// Ids it was shown or stored; only these may be replaced or forgotten.
    allowed: Mutex<HashSet<String>>,
    /// How many memories it stored, replaced and forgot, for the log.
    changes: Mutex<Changes>,
}

/// What one keeper run changed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Changes {
    pub(crate) stored: usize,
    pub(crate) replaced: usize,
    pub(crate) forgotten: usize,
}

/// The keeper's tools on `user`'s memories for one turn, and a way to read what they changed.
pub(crate) fn tools(
    user: &Arc<User>,
    zone: Tz,
    session_id: &str,
    known: &[Hit],
) -> (
    Vec<Arc<dyn Tool>>,
    impl Fn() -> Changes + Send + Sync + 'static,
) {
    let ledger = Arc::new(Ledger {
        user: user.clone(),
        zone,
        session_id: session_id.to_owned(),
        allowed: Mutex::new(known.iter().map(|hit| hit.id.clone()).collect()),
        changes: Mutex::default(),
    });
    let read = ledger.clone();
    let tools: Vec<Arc<dyn Tool>> = vec![
        Arc::new(RememberTool(ledger.clone())),
        Arc::new(ForgetTool(ledger)),
    ];
    (tools, move || *crate::lock(&read.changes))
}

impl Ledger {
    fn allowed(&self, id: &str) -> bool {
        crate::lock(&self.allowed).contains(id)
    }

    fn allow(&self, id: &str) {
        crate::lock(&self.allowed).insert(id.to_owned());
    }

    fn count(&self, change: impl FnOnce(&mut Changes)) {
        change(&mut crate::lock(&self.changes));
    }
}

/// `at` as the keeper writes it: the local `YYYY-MM-DD HH`, with or without minutes, in `zone`.
pub(crate) fn parse_at(text: &str, zone: Tz) -> Result<chrono::DateTime<chrono::Utc>> {
    let text = text.trim().replace('T', " ");
    let local = ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"]
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(&text, format).ok())
        .or_else(|| NaiveDateTime::parse_from_str(&format!("{text}:00"), "%Y-%m-%d %H:%M").ok())
        .or_else(|| {
            NaiveDate::parse_from_str(&text, "%Y-%m-%d")
                .ok()
                .and_then(|day| day.and_hms_opt(0, 0, 0))
        })
        .ok_or_else(|| anyhow!("at must be the local date and hour, like 2026-03-14 15"))?;
    local_instant(local.date(), local.hour(), zone)
        .ok_or_else(|| anyhow!("at is not a time in the user's zone"))
}

fn text_arg<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args.get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

struct RememberTool(Arc<Ledger>);

#[async_trait]
impl Tool for RememberTool {
    fn name(&self) -> &str {
        REMEMBER
    }

    fn description(&self) -> &str {
        "Stores one memory: one short self-contained sentence about one fact, event, action or decision. \
         With replaces, it corrects or updates that known memory, which is kept as its history."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "text": {"type": "string", "description": "One short third-person sentence naming its subject."},
                "at": {"type": "string", "description": "When it happened or was said, in the user's local time: YYYY-MM-DD HH."},
                "kind": {"type": "string", "enum": MemoryKind::VARIANTS},
                "valid_until": {"type": "string", "description": "YYYY-MM-DD of the last day it holds, for plans, deadlines and other things that end."},
                "replaces": {"type": "string", "description": "The id of a known memory this corrects or updates."},
                "reason": {"type": "string", "description": "With replaces: why it changed, in a few words, such as \"the user moved\"."}
            },
            "required": ["text", "at", "kind"],
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        match self.remember(&ctx.args).await {
            Ok(output) => Ok(ToolResult::success(ctx.tool_call_id, output.to_string())),
            Err(error) => Ok(ToolResult::failure(ctx.tool_call_id, format!("{error:#}"))),
        }
    }
}

impl RememberTool {
    async fn remember(&self, args: &Value) -> Result<Value> {
        let ledger = &self.0;
        let text = text_arg(args, "text").ok_or_else(|| anyhow!("text is required"))?;
        let at = parse_at(
            text_arg(args, "at").ok_or_else(|| anyhow!("at is required"))?,
            ledger.zone,
        )?;
        let kind: MemoryKind = text_arg(args, "kind")
            .ok_or_else(|| anyhow!("kind is required"))?
            .parse()
            .map_err(|_| anyhow!("kind must be one of {}", MemoryKind::VARIANTS.join(", ")))?;
        let until = text_arg(args, "valid_until")
            .map(|day| {
                let day = day.get(..10).unwrap_or(day);
                NaiveDate::parse_from_str(day, "%Y-%m-%d")
                    .map_err(|_| anyhow!("valid_until must be YYYY-MM-DD"))
            })
            .transpose()?;
        let fact = Fact {
            content: text,
            category: None,
            source: MemorySource::Learned {},
            valid: Some(Validity { from: None, until }),
            origin: Some(Origin {
                reference: ledger.session_id.clone(),
                quote: None,
            }),
            scope: None,
            at: Some(at),
            kind: Some(kind),
        };

        if let Some(old) = text_arg(args, "replaces") {
            if !ledger.allowed(old) {
                return Err(anyhow!(
                    "{old} is not one of the known memories; leave replaces out to store a new one"
                ));
            }

            let reason = text_arg(args, "reason");

            if ledger
                .user
                .replace_memory_because(old, fact.clone(), reason)
                .await?
            {
                ledger.count(|changes| changes.replaced += 1);
                return Ok(json!({"replaced": true, "id": old}));
            }
        }

        // The same thing done again is a new record, at its own hour.
        if kind.is_record() {
            let id = ledger.user.add_memory(fact).await?;
            ledger.allow(&id);
            ledger.count(|changes| changes.stored += 1);
            return Ok(json!({"stored": true, "id": id}));
        }

        let remembered = ledger.user.remember(fact).await?;
        ledger.allow(&remembered.id);

        if remembered.replaced {
            return Ok(json!({"already_known": true, "id": remembered.id}));
        }

        ledger.count(|changes| changes.stored += 1);
        Ok(json!({"stored": true, "id": remembered.id}))
    }
}

struct ForgetTool(Arc<Ledger>);

#[async_trait]
impl Tool for ForgetTool {
    fn name(&self) -> &str {
        FORGET
    }

    fn description(&self) -> &str {
        "Marks a known memory as no longer true. It is kept as history, with the reason."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": {"type": "string", "description": "The id of the known memory."},
                "reason": {"type": "string", "description": "Why it no longer holds, in a few words."}
            },
            "required": ["id", "reason"],
            "additionalProperties": false
        })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let ledger = &self.0;
        let (Some(id), Some(reason)) = (text_arg(&ctx.args, "id"), text_arg(&ctx.args, "reason"))
        else {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                "id and reason are required",
            ));
        };

        if !ledger.allowed(id) {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                format!("{id} is not one of the known memories"),
            ));
        }

        let forgotten = ledger.user.retract_memory(id, reason).await?;

        if forgotten {
            ledger.count(|changes| changes.forgotten += 1);
        }

        Ok(ToolResult::success(
            ctx.tool_call_id,
            json!({"forgotten": forgotten}).to_string(),
        ))
    }
}

#[cfg(test)]
#[path = "../../tests/memory_memories_keeper.rs"]
mod tests;
