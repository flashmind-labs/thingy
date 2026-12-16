//! What Thingy did in a turn, as the memory keeper reads it: one short line per tool call with its
//! outcome, repeated steps folded together, long outputs cut and secrets blanked out.

use crate::{
    apps::permissions::{
        self, DENIED, SKIPPED as SKIPPED_CALL, ToolApp, describe_action, went_through,
    },
    protocol::SPAWN_AGENT,
    tools::{self, mac::MacTool},
};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use flashmind::{
    core::{Conversation, EntryKind},
    types::ToolCall,
};
use regex::Regex;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

/// Most lines the log keeps; the rest are counted.
const MAX_LINES: usize = 40;
/// Longest line, in characters.
const MAX_LINE_CHARS: usize = 320;
/// How much of a read's or an agent's result a line keeps.
const MAX_RESULT_CHARS: usize = 200;
/// How much of a command's output a line keeps, from its end.
const MAX_TAIL_CHARS: usize = 160;
/// Calls of the same tool with the same outcome in a row folded into one line from this many on.
const FOLD_FROM: usize = 3;

/// Calls that say nothing about what Thingy did for the user.
const SKIPPED: [&str; 5] = [
    tools::SUGGEST_REPLIES,
    tools::memory::NAME,
    tools::skills::NAME,
    super::keeper::REMEMBER,
    super::keeper::FORGET,
];

/// One finished tool call of a turn.
#[derive(Debug, Clone)]
pub(crate) struct DoneCall<'a> {
    pub(crate) name: &'a str,
    pub(crate) args: &'a Value,
    /// What the call showed when it started, such as `On the Mac: click "Save"`.
    pub(crate) description: Option<&'a str>,
    /// An app call as the actions log names it, with the records it touched from earlier reads.
    pub(crate) action: Option<String>,
    pub(crate) output: &'a str,
    pub(crate) success: bool,
    pub(crate) at: DateTime<Utc>,
}

/// The calls made in `conversation` since `since`, each with its result, in order.
/// `descriptions` and `failed` are by call id, from the run's events.
pub(crate) fn calls_since<'a>(
    conversation: &'a Conversation,
    since: DateTime<Utc>,
    descriptions: &'a HashMap<String, String>,
    failed: &HashSet<String>,
) -> Vec<DoneCall<'a>> {
    let entries = conversation.entries();
    let calls: HashMap<&str, &ToolCall> = entries
        .iter()
        .filter_map(|entry| match &entry.kind {
            EntryKind::Assistant {
                tool_calls: Some(calls),
                ..
            } => Some(calls),
            _ => None,
        })
        .flatten()
        .map(|call| (call.id.as_str(), call))
        .collect();
    entries
        .iter()
        .filter(|entry| entry.timestamp >= since)
        .filter_map(|entry| match &entry.kind {
            EntryKind::Tool {
                call_id, output, ..
            } => {
                let call = calls.get(call_id.as_str())?;
                Some(DoneCall {
                    name: &call.name,
                    args: &call.arguments,
                    description: descriptions.get(call_id).map(String::as_str),
                    action: permissions::lookup(&call.name)
                        .map(|(app, _)| describe_action(&app, call, conversation)),
                    output,
                    success: !failed.contains(call_id) && went_through(output),
                    at: entry.timestamp,
                })
            }
            _ => None,
        })
        .collect()
}

/// The "Thingy did" log of `calls`, each line led by its local time in `zone`.
pub(crate) fn log(calls: &[DoneCall<'_>], zone: Tz) -> Vec<String> {
    let lines: Vec<(&str, bool, String, String)> = calls
        .iter()
        .filter(|call| !SKIPPED.contains(&call.name))
        .map(|call| {
            let time = call.at.with_timezone(&zone).format("%H:%M").to_string();
            (call.name, call.success, time, redact(&line(call)))
        })
        .collect();
    let mut log = Vec::new();
    let mut index = 0;

    while index < lines.len() {
        let (name, success, time, text) = &lines[index];
        let run = lines[index..]
            .iter()
            .take_while(|(other, ok, _, _)| other == name && ok == success)
            .count();

        if run >= FOLD_FROM {
            let (_, _, _, last) = &lines[index + run - 1];
            let outcome = if *success { "all done" } else { "all failed" };
            log.push(shorten(format!(
                "{time} {run} times, {outcome}: {text} ... last: {last}"
            )));
            index += run;
            continue;
        }

        log.push(shorten(format!("{time} {text}")));
        index += 1;
    }

    if log.len() > MAX_LINES {
        let more = log.len() - MAX_LINES;
        log.truncate(MAX_LINES);
        log.push(format!("... and {more} more steps"));
    }

    log
}

fn shorten(text: String) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    permissions::shorten(&text, MAX_LINE_CHARS)
}

/// One call as a line, without its time.
fn line(call: &DoneCall<'_>) -> String {
    if let Ok(tool) = call.name.parse::<MacTool>() {
        return mac_line(tool, call);
    }

    match call.name {
        tools::server_shell::NAME => return command_line("on the server", call),
        tools::shell::NAME => return command_line("on the Mac", call),
        tools::attach_file::NAME => return attach_line(call),
        SPAWN_AGENT => {
            let task = text_arg(call.args, "task")
                .or_else(|| text_arg(call.args, "prompt"))
                .unwrap_or_default();
            return format!(
                "an agent worked on \"{}\": {}",
                clip(&task, 120),
                outcome(call, MAX_RESULT_CHARS)
            );
        }
        _ => {}
    }

    if let Some((app, acts)) = permissions::lookup(call.name) {
        let action = call.action.clone().unwrap_or_else(|| {
            let call = ToolCall {
                id: String::new(),
                name: call.name.to_owned(),
                arguments: call.args.clone(),
            };
            describe_action(&app, &call, &Conversation::new())
        });
        // An acting call's arguments say what it did; a read's result says what it found.
        let chars = if acts.on(call.args) && !matches!(app, ToolApp::Media) {
            0
        } else {
            MAX_RESULT_CHARS
        };
        return format!("{action}: {}", outcome(call, chars));
    }

    let what = call
        .description
        .map(|description| description.trim_end_matches(['…', '.']).to_owned())
        .unwrap_or_else(|| format!("{} {}", call.name, clip(&call.args.to_string(), 120)));
    format!("{what}: {}", outcome(call, MAX_RESULT_CHARS))
}

/// "done", "failed: why" or, with `chars`, the start of what it returned.
fn outcome(call: &DoneCall<'_>, chars: usize) -> String {
    let text = call.output.split_whitespace().collect::<Vec<_>>().join(" ");

    match (call.success, chars) {
        (false, _) if call.output == DENIED => "the user did not allow it".to_owned(),
        (false, _) if call.output == SKIPPED_CALL => "not done".to_owned(),
        (false, _) => format!("failed: {}", clip(&text, 160)),
        (true, 0) => "done".to_owned(),
        (true, _) if text.is_empty() => "done".to_owned(),
        (true, chars) => format!("done, returned: {}", clip(&text, chars)),
    }
}

/// What a Mac step did, from what the Mac said it did; reads never keep the screen's contents.
fn mac_line(tool: MacTool, call: &DoneCall<'_>) -> String {
    let what = match tool {
        MacTool::Look => "looked at the Mac's screen".to_owned(),
        MacTool::Screenshot => "took a screenshot of the Mac".to_owned(),
        MacTool::ChromeTabs => "listed Chrome's tabs".to_owned(),
        MacTool::ChromeRead => "read the page open in Chrome".to_owned(),
        MacTool::ChromeFind => format!(
            "looked for \"{}\" in Chrome",
            clip(&text_arg(call.args, "text").unwrap_or_default(), 60)
        ),
        MacTool::Type | MacTool::ChromeType => {
            let typed = text_arg(call.args, "text").unwrap_or_default();
            let typed = if looks_secret(&typed) {
                "[hidden text]".to_owned()
            } else {
                format!("\"{}\"", clip(&typed, 80))
            };
            let place = if tool.in_chrome() {
                "in Chrome"
            } else {
                "on the Mac"
            };
            format!("typed {typed} {place}")
        }
        _ => call
            .description
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{} {}", call.name, clip(&call.args.to_string(), 80))),
    };

    if !call.success {
        return format!("{what}: failed: {}", clip(call.output, 160));
    }

    // A click's result names what it clicked, such as `Clicked button "Send".`
    let said = call.output.lines().next().unwrap_or_default().trim();
    let acted = tool.acts() && !matches!(tool, MacTool::Type | MacTool::ChromeType);

    if acted && !said.is_empty() && said != "Done." {
        // A click's own words say more than "click element 12".
        if matches!(tool, MacTool::Click | MacTool::ChromeClick) {
            return clip(said, 160);
        }

        return format!("{what}: {}", clip(said, 160));
    }

    what
}

/// A shell command, its exit code and the end of what it printed.
fn command_line(place: &str, call: &DoneCall<'_>) -> String {
    let command = text_arg(call.args, "command").unwrap_or_default();
    let mut lines = call.output.lines();
    let ended = lines.next().unwrap_or_default().trim().to_owned();
    let rest: String = lines
        .filter(|line| !line.trim().is_empty() && !line.ends_with(": (nothing)"))
        .filter(|line| !matches!(line.trim(), "stdout:" | "stderr:"))
        .collect::<Vec<_>>()
        .join(" ");
    let rest = rest.split_whitespace().collect::<Vec<_>>().join(" ");
    let tail = tail(&rest, MAX_TAIL_CHARS);
    let ended = if call.success || ended.starts_with("Exit code") {
        ended
    } else {
        format!("failed: {}", clip(call.output, 160))
    };
    let mut line = format!("ran `{}` {place}: {ended}", clip(&command, 160));

    if !tail.is_empty() {
        line.push_str(&format!(" Output ends: {tail}"));
    }

    line
}

fn attach_line(call: &DoneCall<'_>) -> String {
    let source = text_arg(call.args, "name")
        .or_else(|| text_arg(call.args, "path"))
        .or_else(|| text_arg(call.args, "url"))
        .unwrap_or_else(|| "a file".to_owned());
    let mut line = format!("sent the user the file {}", clip(&source, 120));

    if let Some(caption) = text_arg(call.args, "caption") {
        line.push_str(&format!(" (\"{}\")", clip(&caption, 80)));
    }

    format!("{line}: {}", outcome(call, 0))
}

fn text_arg(args: &Value, name: &str) -> Option<String> {
    args.get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn clip(text: &str, chars: usize) -> String {
    permissions::shorten(text.trim(), chars)
}

/// The last `chars` characters of `text`.
fn tail(text: &str, chars: usize) -> String {
    let count = text.chars().count();

    if count <= chars {
        return text.to_owned();
    }

    format!(
        "...{}",
        text.chars().skip(count - chars).collect::<String>()
    )
}

/// Text typed into a field that reads like a password or a code: one word mixing letters with
/// digits or symbols, and not an address or a link.
fn looks_secret(text: &str) -> bool {
    let text = text.trim();
    let one_word = !text.is_empty() && !text.contains(char::is_whitespace);
    let letters = text.chars().any(char::is_alphabetic);
    let others = text.chars().any(|c| !c.is_alphabetic());
    let digits_only = text.chars().all(|c| c.is_ascii_digit());
    let address = text.contains('@') || text.contains("://") || text.starts_with("www.");
    // A one-time code, or a password.
    (one_word && digits_only && (4..=8).contains(&text.len()))
        || (one_word && letters && others && text.chars().count() >= 6 && !address)
}

static SECRETS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    let rules = [
        // `password: x`, `api_key=x`, "the code is 123456".
        (
            r#"(?i)\b(pass(?:word|wd|code|phrase)?|pwd|pin|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|client[_-]?secret|authorization|cookie|otp|(?:verification|security|login|one[- ]time|2fa)\s+code)(["']?\s*(?:[:=]|\bis\b)\s*)("[^"]*"|'[^']*'|\S+)"#,
            "$1$2[redacted]",
        ),
        (r"(?i)\bbearer\s+[A-Za-z0-9._~+/=-]+", "Bearer [redacted]"),
        (
            r"(?i)([?&](?:token|key|sig|signature|code|access_token|auth|password)=)[^&\s]+",
            "$1[redacted]",
        ),
        // Keys and tokens by their shape.
        (
            r"\b(?:sk|pk|rk)-[A-Za-z0-9_-]{16,}|\bgh[pousr]_[A-Za-z0-9]{20,}|\bxox[abprs]-[A-Za-z0-9-]{10,}|\bAKIA[0-9A-Z]{16}\b",
            "[redacted]",
        ),
        (
            r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+",
            "[redacted]",
        ),
        (r"\b[A-Za-z0-9+_-]{40,}={0,2}", "[redacted]"),
        (r"\b[0-9a-fA-F]{32,}\b", "[redacted]"),
        // Card and account numbers.
        (r"\b(?:\d[ -]?){12,18}\d\b", "[redacted number]"),
    ];
    rules
        .into_iter()
        .filter_map(|(pattern, with)| match Regex::new(pattern) {
            Ok(regex) => Some((regex, with)),
            Err(error) => {
                log::error!("secret pattern does not compile: {error}");
                None
            }
        })
        .collect()
});

/// `text` with passwords, keys, tokens and card numbers blanked out.
pub(crate) fn redact(text: &str) -> String {
    SECRETS.iter().fold(text.to_owned(), |text, (regex, with)| {
        regex.replace_all(&text, *with).into_owned()
    })
}

#[cfg(test)]
#[path = "../../tests/memory_memories_did.rs"]
mod tests;
