//! The planner's command lines: one command a line, read as the model
//! writes them. A line runs once its newline arrives; the words of a `say`
//! line, and of a line that is not a command at all, go out as they come.
//!
//! ```text
//! click #12 | click "Save" [right|double]     double #12
//! type "text" | type #12 "text"               press cmd+t
//! scroll down [N] [#12]                       open "Safari" | open https://...
//! look                                        find "Send"
//! screenshot ["what to look for"]             wait 500
//! say "short line"                            done ["short line"]
//! task "a job for the full assistant"
//! ```
//!
//! The reader takes what models write: bullets, numbering, backticks, code
//! fences, smart quotes and `click(#12)`.

use crate::protocol::desktop::{KeyPress, MouseButton};
use std::{str::FromStr, time::Duration};

/// The longest wait a line may ask for.
pub(crate) const MAX_WAIT: Duration = Duration::from_secs(5);
/// Lines a scroll moves when the line does not say.
const SCROLL_LINES: i32 = 5;
const MAX_SCROLL_LINES: i32 = 50;
/// The longest text a line may type.
const MAX_TYPE_CHARS: usize = 2000;

/// What a click, a scroll or typing points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Spot {
    /// An element's number in the last list the model was shown.
    Element(u32),
    /// An element found by its name in that list.
    Named(String),
}

/// One command line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Line {
    Click {
        at: Spot,
        button: MouseButton,
        count: u8,
    },
    /// Types into `into` after clicking it, else into whatever has focus.
    Type {
        into: Option<Spot>,
        text: String,
    },
    Press(KeyPress),
    Scroll {
        at: Option<Spot>,
        dx: i32,
        dy: i32,
    },
    /// An app by name or bundle id, or a URL.
    Open(String),
    /// The frontmost app's elements again, for the next pass.
    Look,
    /// The elements whose names hold these words, for the next pass.
    Find(String),
    /// A screenshot described, for the next pass, when the list lacks what is needed.
    Screenshot(String),
    Wait(Duration),
    /// Words for the user.
    Say(String),
    /// The request is done, with an optional last line for the user.
    Done(Option<String>),
    /// A job for the full assistant, with its memory and apps.
    Task(String),
}

impl Line {
    /// Whether the next lines of the pass must wait for the model to see
    /// the screen again: reading it, or opening something that changes it.
    pub(crate) fn ends_pass(&self) -> bool {
        matches!(
            self,
            Self::Look | Self::Find(_) | Self::Screenshot(_) | Self::Open(_)
        )
    }
}

/// Every verb a line may start with, aliases included.
const VERBS: &[&str] = &[
    "click",
    "double",
    "doubleclick",
    "rightclick",
    "type",
    "write",
    "press",
    "key",
    "keys",
    "hotkey",
    "scroll",
    "open",
    "open_url",
    "look",
    "find",
    "screenshot",
    "wait",
    "sleep",
    "say",
    "done",
    "finish",
    "task",
];

impl FromStr for Line {
    type Err = String;

    fn from_str(line: &str) -> Result<Self, Self::Err> {
        let line = clean(line);
        let (verb, rest) = split_word(&line);
        let verb = verb.to_lowercase();
        let rest = rest.trim();

        match verb.as_str() {
            "click" | "double" | "doubleclick" | "rightclick" => {
                let (at, tail) = spot(rest)?.ok_or("click needs #N or a quoted name")?;
                let mut button = MouseButton::Left;
                let mut count = if verb.starts_with("double") { 2 } else { 1 };

                if verb == "rightclick" {
                    button = MouseButton::Right;
                }

                for word in tail.split_whitespace() {
                    match word.to_lowercase().as_str() {
                        "right" => button = MouseButton::Right,
                        "double" | "x2" => count = 2,
                        "left" => {}
                        other => return Err(format!("click does not take {other:?}")),
                    }
                }

                Ok(Self::Click { at, button, count })
            }
            "type" | "write" => {
                let (into, tail) = match rest.strip_prefix('#') {
                    Some(_) => {
                        let (at, tail) = spot(rest)?.ok_or("type #N needs a number")?;
                        (Some(at), tail)
                    }
                    None => (None, rest),
                };
                let text = text(tail);

                if text.is_empty() {
                    return Err("type needs the text, in quotes".to_owned());
                }

                if text.chars().count() > MAX_TYPE_CHARS {
                    return Err(format!("type takes at most {MAX_TYPE_CHARS} characters"));
                }

                Ok(Self::Type { into, text })
            }
            "press" | "key" | "keys" | "hotkey" => {
                let keys = text(rest);
                let keys = keys.split_whitespace().collect::<Vec<_>>().join("+");
                Ok(Self::Press(keys.parse::<KeyPress>()?))
            }
            "scroll" => scroll(rest),
            "open" | "open_url" => {
                let target = text(rest);

                if target.is_empty() {
                    return Err("open needs an app or a URL".to_owned());
                }

                Ok(Self::Open(target))
            }
            "look" => Ok(Self::Look),
            "find" => {
                let name = text(rest);

                if name.is_empty() {
                    return Err("find needs a name, in quotes".to_owned());
                }

                Ok(Self::Find(name))
            }
            "screenshot" => Ok(Self::Screenshot(text(rest))),
            "wait" | "sleep" => {
                let ms = rest
                    .trim_end_matches("ms")
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| "wait needs milliseconds, such as wait 500")?;
                Ok(Self::Wait(Duration::from_millis(ms).min(MAX_WAIT)))
            }
            "say" => Ok(Self::Say(text(rest))),
            "done" | "finish" => {
                let said = text(rest);
                Ok(Self::Done((!said.is_empty()).then_some(said)))
            }
            "task" => {
                let goal = text(rest);

                if goal.is_empty() {
                    return Err("task needs the job, in quotes".to_owned());
                }

                Ok(Self::Task(goal))
            }
            _ => Err(format!("{verb:?} is not a command")),
        }
    }
}

fn scroll(rest: &str) -> Result<Line, String> {
    let (way, tail) = split_word(rest);
    let mut lines = SCROLL_LINES;
    let mut at = None;
    let mut tail = tail.trim();

    while !tail.is_empty() {
        if let Some((found, after)) = spot(tail)? {
            at = Some(found);
            tail = after.trim();
            continue;
        }

        let (word, after) = split_word(tail);
        lines = word
            .parse::<i32>()
            .map_err(|_| format!("scroll does not take {word:?}"))?
            .clamp(1, MAX_SCROLL_LINES);
        tail = after.trim();
    }

    let (dx, dy) = match way.to_lowercase().as_str() {
        "down" => (0, lines),
        "up" => (0, -lines),
        "right" => (lines, 0),
        "left" => (-lines, 0),
        _ => return Err("scroll needs up, down, left or right".to_owned()),
    };
    Ok(Line::Scroll { at, dx, dy })
}

/// A spot at the start of `text`, and what follows it.
fn spot(text: &str) -> Result<Option<(Spot, &str)>, String> {
    let text = text.trim_start();

    if let Some(number) = text.strip_prefix('#') {
        let end = number
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(number.len());
        let index = number[..end]
            .parse::<u32>()
            .map_err(|_| "#N needs a number")?;
        return Ok(Some((Spot::Element(index), &number[end..])));
    }

    match quoted(text) {
        Some((name, tail)) if !name.trim().is_empty() => {
            Ok(Some((Spot::Named(name.trim().to_owned()), tail)))
        }
        _ => Ok(None),
    }
}

/// The text a line carries: a quoted string, else the rest of the line.
fn text(rest: &str) -> String {
    let rest = rest.trim();

    match quoted(rest) {
        Some((text, _)) => text,
        None => rest.trim().to_owned(),
    }
}

/// A quoted string at the start of `text`, unescaped, and what follows it.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut chars = text.char_indices();
    let (_, open) = chars.next()?;

    if !matches!(open, '"' | '\'') {
        return None;
    }

    let mut out = String::new();

    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some((_, 'n')) => out.push('\n'),
                Some((_, 't')) => out.push('\t'),
                Some((_, other)) => out.push(other),
                None => {}
            },
            c if c == open => return Some((out, &text[i + c.len_utf8()..])),
            c => out.push(c),
        }
    }

    None
}

/// `line` without the bullets, numbering, backticks and call parentheses
/// models put around commands, and with plain quotes.
fn clean(line: &str) -> String {
    let line: String = line
        .chars()
        .map(|c| match c {
            '\u{201c}' | '\u{201d}' | '\u{201e}' => '"',
            '\u{2018}' | '\u{2019}' => '\'',
            c => c,
        })
        .collect();
    let mut line = line.trim().trim_matches('`').trim();
    line = line
        .trim_start_matches(['-', '*', '>', '\u{2022}'])
        .trim_start();
    let digits = line.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);

    if digits > 0 && line[digits..].starts_with(['.', ')']) {
        line = line[digits + 1..].trim_start();
    }

    let line = line.trim_end_matches(';').trim();
    // click(#12) and press(cmd+t) become click #12 and press cmd+t.
    let (verb, _) = split_word(line);

    if let Some(open) = verb.find('(')
        && line.ends_with(')')
    {
        let inner = &line[open + 1..line.len() - 1];
        return format!("{} {inner}", &verb[..open]);
    }

    line.to_owned()
}

/// The first word of `text` and the rest.
fn split_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();

    match text.find(char::is_whitespace) {
        Some(end) => (&text[..end], &text[end..]),
        None => (text, ""),
    }
}

/// What the reader made of the model's text so far.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Piece {
    /// Words for the user, as they come.
    Said(String),
    /// A whole command line, or why the line is not one.
    Line {
        raw: String,
        line: Result<Line, String>,
    },
}

/// How the line being written is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Too little of it came to tell.
    Unknown,
    /// A `say` line: its words go out as they come.
    Say,
    /// Not a command: the user reads it as it comes.
    Prose,
    /// A command, run once whole.
    Command,
    /// A code fence or an empty line: nothing.
    Skip,
}

/// Reads the model's text as it streams.
#[derive(Debug)]
pub(crate) struct LineReader {
    line: String,
    kind: Kind,
    /// Characters of the current line's words already sent.
    sent: usize,
    /// Words went out before, so the next line's start with a space.
    said_any: bool,
}

impl Default for LineReader {
    fn default() -> Self {
        Self {
            line: String::new(),
            kind: Kind::Unknown,
            sent: 0,
            said_any: false,
        }
    }
}

impl LineReader {
    /// Takes the next piece of the model's text.
    pub(crate) fn push(&mut self, delta: &str) -> Vec<Piece> {
        let mut out = Vec::new();
        let mut rest = delta;

        while let Some(end) = rest.find('\n') {
            self.line.push_str(&rest[..end]);
            self.line_done(&mut out);
            rest = &rest[end + 1..];
        }

        self.line.push_str(rest);
        self.partial(&mut out);
        out
    }

    /// The model is done: the last line counts even without its newline.
    pub(crate) fn finish(&mut self) -> Vec<Piece> {
        let mut out = Vec::new();

        if !self.line.trim().is_empty() {
            self.line_done(&mut out);
        }

        out
    }

    fn partial(&mut self, out: &mut Vec<Piece>) {
        if self.kind == Kind::Unknown {
            self.kind = kind(&self.line, false);
        }

        if let Some(words) = self.words(false) {
            self.send(words, out);
        }
    }

    fn line_done(&mut self, out: &mut Vec<Piece>) {
        if self.kind == Kind::Unknown {
            self.kind = kind(&self.line, true);
        }

        match self.kind {
            Kind::Say | Kind::Prose => {
                if let Some(words) = self.words(true) {
                    self.send(words, out);
                }
            }
            Kind::Command => out.push(Piece::Line {
                raw: clean(&self.line),
                line: self.line.parse(),
            }),
            Kind::Unknown | Kind::Skip => {}
        }

        self.line.clear();
        self.kind = Kind::Unknown;
        self.sent = 0;
    }

    /// The words of the current line not sent yet; `whole` once the line ended.
    fn words(&self, whole: bool) -> Option<String> {
        let words = match self.kind {
            Kind::Say => say_words(&self.line, whole),
            Kind::Prose => self.line.trim_start().to_owned(),
            _ => return None,
        };
        let words = if whole && self.kind == Kind::Prose {
            words.trim_end().to_owned()
        } else {
            words
        };
        let new: String = words.chars().skip(self.sent).collect();
        (!new.is_empty()).then_some(new)
    }

    fn send(&mut self, words: String, out: &mut Vec<Piece>) {
        let first = self.sent == 0;
        self.sent += words.chars().count();

        let words = if first && self.said_any {
            format!(" {words}")
        } else {
            words
        };
        self.said_any = true;
        out.push(Piece::Said(words));
    }
}

/// How `line` reads; `whole` once its newline came.
fn kind(line: &str, whole: bool) -> Kind {
    let cleaned = clean(line);

    if cleaned.is_empty() || cleaned.starts_with("```") || line.trim_start().starts_with("```") {
        return if whole { Kind::Skip } else { Kind::Unknown };
    }

    let (verb, rest) = split_word(&cleaned);
    // The verb is whole once a space or a quote follows it, or the line ended.
    let verb_whole = whole || !rest.is_empty() || cleaned.ends_with(char::is_whitespace);
    let verb = verb.to_lowercase();
    let verb = verb.split('(').next().unwrap_or_default();

    if !verb_whole {
        // Could still become a verb.
        if VERBS.iter().any(|v| v.starts_with(verb)) {
            return Kind::Unknown;
        }

        return Kind::Prose;
    }

    match verb {
        "say" => Kind::Say,
        verb if VERBS.contains(&verb) => Kind::Command,
        _ => Kind::Prose,
    }
}

/// The words of a `say` line so far, without its quotes; `whole` once it ended.
fn say_words(line: &str, whole: bool) -> String {
    let cleaned = clean(line);
    let (_, rest) = split_word(&cleaned);
    let rest = rest.trim_start();

    if whole {
        return text(rest);
    }

    let Some(open) = rest.chars().next() else {
        return String::new();
    };

    if !matches!(open, '"' | '\'') {
        return rest.to_owned();
    }

    let mut out = String::new();
    let mut chars = rest[open.len_utf8()..].chars();

    while let Some(c) = chars.next() {
        match c {
            // An escape cut in half waits for its second character.
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => break,
            },
            c if c == open => break,
            c => out.push(c),
        }
    }

    out
}

#[cfg(test)]
#[path = "../../tests/agent_planner_lines.rs"]
mod tests;
