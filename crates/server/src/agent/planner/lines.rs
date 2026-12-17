//! The planner's command lines: one command a line, read as the model
//! writes them. A line runs once its newline arrives; the words of a line
//! that is not a command go out as they come. A `say` line is held: the
//! user reads one result, not each step's line.
//!
//! ```text
//! click #12 | click "Save" [right|double]     double #12
//! type "text" | type #12 "text"               press cmd+t
//! scroll down [N] [#12]                       open "Safari" | open https://...
//! look | look more                           find "Send"
//! page | page click #7 | page type #7 "t" [submit]   (the page in Chrome)
//! screenshot ["what to look for"]             wait 500
//! see ["what to read"]                       (a picture of the screen)
//! say "short line"                            done ["short line"]
//! task "a job for the full assistant"       run "shell command"
//! background | foreground                     (where the task works)
//! ```
//!
//! The reader takes what models write: bullets, numbering, backticks, code
//! fences, smart quotes and `click(#12)`. DeepSeek sometimes writes its own
//! function-call markup instead (`<｜DSML｜invoke name="click">...`): a call
//! that names a command becomes that command line, and no markup reaches the
//! user.

use crate::protocol::desktop::{KeyPress, MouseButton, Work};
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
    /// All of them, where `Look` shows those that match the request.
    LookMore,
    /// The elements whose names hold these words, for the next pass.
    Find(String),
    /// The page in Chrome's front tab, its elements numbered, for the next pass.
    Page,
    /// Clicks an element of the last page read.
    PageClick(Spot),
    /// Puts text in a field of the last page read, pressing Return after it when `submit`.
    PageType {
        at: Spot,
        text: String,
        submit: bool,
    },
    /// A screenshot described, for the next pass, when the list lacks what is needed.
    Screenshot(String),
    /// A picture of the screen for the model itself, for the next pass,
    /// to read what the list cuts short; the words say what it looks for.
    See(String),
    Wait(Duration),
    /// Words for the user.
    Say(String),
    /// The request is done, with an optional last line for the user.
    Done(Option<String>),
    /// A job for the full assistant, with its memory and apps.
    Task(String),
    /// A shell command on the Mac, whose output goes back to the model.
    Run(String),
    /// A shell command on Thingy's own server, whose output goes back to the model.
    Server(String),
    /// Where the task works on the Mac from now on: beside the user, who
    /// keeps their pointer, keyboard and window, or in front.
    Work(Work),
}

impl Line {
    /// Whether the next lines of the pass must wait for the model to see
    /// the screen again: reading it, or opening something that changes it.
    /// On a Mac that sends the screen an action left, lines after an open
    /// run on, naming elements of the new screen by name.
    pub(crate) fn ends_pass(&self) -> bool {
        matches!(
            self,
            Self::Look
                | Self::LookMore
                | Self::Find(_)
                | Self::Page
                | Self::Screenshot(_)
                | Self::See(_)
                | Self::Open(_)
                | Self::Run(_)
                | Self::Server(_)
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
    "page",
    "screenshot",
    "see",
    "wait",
    "sleep",
    "say",
    "done",
    "finish",
    "task",
    "run",
    "server",
    "background",
    "foreground",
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
            "look" => match text(rest).to_lowercase().as_str() {
                "" => Ok(Self::Look),
                "more" | "all" => Ok(Self::LookMore),
                other => Err(format!(
                    "look does not take {other:?}; write find \"words\""
                )),
            },
            "find" => {
                let name = text(rest);

                if name.is_empty() {
                    return Err("find needs a name, in quotes".to_owned());
                }

                Ok(Self::Find(name))
            }
            "page" => page(rest),
            "screenshot" => Ok(Self::Screenshot(text(rest))),
            "see" => Ok(Self::See(text(rest))),
            "wait" | "sleep" => {
                let ms = rest
                    .trim_end_matches("ms")
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| "wait needs milliseconds, such as wait 500")?;
                Ok(Self::Wait(Duration::from_millis(ms).min(MAX_WAIT)))
            }
            "say" => Ok(Self::Say(text(rest))),
            "background" | "foreground" if !text(rest).is_empty() => {
                Err(format!("{verb} takes nothing after it"))
            }
            "background" => Ok(Self::Work(Work::Background)),
            "foreground" => Ok(Self::Work(Work::Foreground)),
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
            "run" => {
                let command = text(rest);

                if command.is_empty() {
                    return Err("run needs the command, in quotes".to_owned());
                }

                Ok(Self::Run(command))
            }
            "server" => {
                let command = text(rest);

                if command.is_empty() {
                    return Err("server needs the command, in quotes".to_owned());
                }

                Ok(Self::Server(command))
            }
            _ => Err(format!("{verb:?} is not a command")),
        }
    }
}

/// `page`, `page click #N` or `page type #N "text" [submit]`.
fn page(rest: &str) -> Result<Line, String> {
    let (verb, tail) = split_word(rest);

    match verb.to_lowercase().as_str() {
        "" | "read" => Ok(Line::Page),
        "click" => {
            let (at, tail) = spot(tail)?.ok_or("page click needs #N or a quoted name")?;

            if !tail.trim().is_empty() {
                return Err(format!("page click does not take {:?}", tail.trim()));
            }

            Ok(Line::PageClick(at))
        }
        "type" => {
            let (at, tail) = spot(tail)?.ok_or("page type needs #N or a quoted name")?;
            let tail = tail.trim();
            let (text, after) = match quoted(tail) {
                Some((text, after)) => (text, after.trim()),
                None => return Err("page type needs the text, in quotes".to_owned()),
            };
            let submit = match after.to_lowercase().as_str() {
                "" => false,
                "submit" | "return" | "enter" => true,
                other => return Err(format!("page type does not take {other:?}")),
            };

            if text.chars().count() > MAX_TYPE_CHARS {
                return Err(format!("type takes at most {MAX_TYPE_CHARS} characters"));
            }

            Ok(Line::PageType { at, text, submit })
        }
        other => Err(format!("page does not take {other:?}")),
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

    // Models sometimes write the list's own `[12]` for `#12`.
    if let Some(number) = text.strip_prefix('[')
        && let Some((number, tail)) = number.split_once(']')
        && let Ok(index) = number.trim_start_matches('#').parse::<u32>()
    {
        return Ok(Some((Spot::Element(index), tail)));
    }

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
    markup: Markup,
    /// The text read so far, with markup calls written as command lines.
    written: String,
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
            markup: Markup::new(true),
            written: String::new(),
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
        let mut text = String::new();
        self.markup.push(delta, &mut text);
        self.read(&text)
    }

    /// The model is done: the last line counts even without its newline.
    pub(crate) fn finish(&mut self) -> Vec<Piece> {
        let mut text = String::new();
        self.markup.finish(&mut text);
        let mut out = self.read(&text);

        if !self.line.trim().is_empty() {
            self.line_done(&mut out);
        }

        out
    }

    /// What the model wrote, as command lines and words, for its history.
    pub(crate) fn written(&self) -> &str {
        &self.written
    }

    fn read(&mut self, text: &str) -> Vec<Piece> {
        self.written.push_str(text);
        let mut out = Vec::new();
        let mut rest = text;

        while let Some(end) = rest.find('\n') {
            self.line.push_str(&rest[..end]);
            self.line_done(&mut out);
            rest = &rest[end + 1..];
        }

        self.line.push_str(rest);
        self.partial(&mut out);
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
            Kind::Prose => {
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
        verb if VERBS.contains(&verb) => Kind::Command,
        _ => Kind::Prose,
    }
}

/// `text` without model markup: DeepSeek's call blocks and `<｜...｜>` tags.
pub(crate) fn plain(text: &str) -> String {
    let mut markup = Markup::new(false);
    let mut out = String::new();
    markup.push(text, &mut out);
    markup.finish(&mut out);
    out
}

/// The longest tag held back while waiting for its `>`.
const MAX_TAG: usize = 300;

/// Takes model markup out of the text as it streams: a DeepSeek call block
/// (`<｜DSML｜function_calls>` .. `</｜DSML｜function_calls>`, with `|` or
/// `｜` bars) and any other `<｜...｜>` tag. A call that names a command
/// becomes that command on a line of its own when `translate` is set.
#[derive(Debug)]
struct Markup {
    translate: bool,
    /// Text that may be the start of a tag, until the rest comes.
    held: String,
    block: Option<Block>,
}

/// A call block being read.
#[derive(Debug, Default)]
struct Block {
    /// Opened by a calls tag, so only its closing tag ends it.
    outer: bool,
    invoke: Option<Invoke>,
}

/// A call in a block: its name and its parameters, by name when given.
#[derive(Debug, Default)]
struct Invoke {
    name: String,
    params: Vec<(Option<String>, String)>,
    /// The parameter being read.
    param: Option<(Option<String>, String)>,
    /// Text in the call outside any parameter tag.
    loose: String,
}

impl Markup {
    fn new(translate: bool) -> Self {
        Self {
            translate,
            held: String::new(),
            block: None,
        }
    }

    fn push(&mut self, delta: &str, out: &mut String) {
        let mut text = std::mem::take(&mut self.held);
        text.push_str(delta);
        let mut rest = text.as_str();

        while let Some(start) = rest.find('<') {
            self.text(&rest[..start], out);
            rest = &rest[start..];

            match opens_tag(rest) {
                None => {
                    self.held = rest.to_owned();
                    return;
                }
                Some(false) => {
                    self.text("<", out);
                    rest = &rest[1..];
                    continue;
                }
                Some(true) => {}
            }

            match rest.find('>') {
                Some(end) => {
                    self.tag(&rest[1..end], out);
                    rest = &rest[end + 1..];
                }
                None if rest.len() < MAX_TAG => {
                    self.held = rest.to_owned();
                    return;
                }
                None => {
                    self.text("<", out);
                    rest = &rest[1..];
                }
            }
        }

        self.text(rest, out);
    }

    /// The model is done: a tag cut short and an unfinished call are dropped.
    fn finish(&mut self, out: &mut String) {
        let held = std::mem::take(&mut self.held);

        if opens_tag(&held) != Some(true) {
            self.text(&held, out);
        }

        self.block = None;
    }

    fn text(&mut self, text: &str, out: &mut String) {
        match &mut self.block {
            None => out.push_str(text),
            Some(Block {
                invoke: Some(invoke),
                ..
            }) => match &mut invoke.param {
                Some((_, value)) => value.push_str(text),
                None => invoke.loose.push_str(text),
            },
            // Space between a block's tags.
            Some(_) => {}
        }
    }

    /// Takes one tag, given without its `<` and `>`.
    fn tag(&mut self, tag: &str, out: &mut String) {
        let (closing, tag) = match tag.strip_prefix('/') {
            Some(tag) => (true, tag),
            None => (false, tag),
        };
        let tag = tag.replace(['｜', '|'], " ");
        let mut words = tag.split_whitespace();
        let keyword = loop {
            match words.next() {
                Some(word) if word.eq_ignore_ascii_case("dsml") => continue,
                Some(word) => break word.to_lowercase().replace('\u{2581}', "_"),
                None => return,
            }
        };
        let attributes = words.collect::<Vec<_>>().join(" ");

        if keyword.ends_with("calls") || keyword.starts_with("tool_calls") {
            if closing || keyword.ends_with("_end") {
                self.end_block(out);
            } else {
                self.start_block(true, out);
            }

            return;
        }

        match (keyword.as_str(), closing) {
            ("invoke", false) => {
                self.start_block(false, out);
                let invoke = Invoke {
                    name: attribute(&attributes, "name").unwrap_or_default(),
                    ..Invoke::default()
                };

                if let Some(block) = &mut self.block {
                    block.invoke = Some(invoke);
                }
            }
            ("invoke", true) => {
                let Some(block) = &mut self.block else {
                    return;
                };
                let invoke = block.invoke.take();

                if !block.outer {
                    self.block = None;
                }

                if let Some(invoke) = invoke {
                    self.call(invoke, out);
                }
            }
            ("parameter", false) => {
                self.start_block(false, out);

                if let Some(Block {
                    invoke: Some(invoke),
                    ..
                }) = &mut self.block
                {
                    invoke.param = Some((attribute(&attributes, "name"), String::new()));
                }
            }
            ("parameter", true) => {
                if let Some(Block {
                    invoke: Some(invoke),
                    ..
                }) = &mut self.block
                {
                    let param = invoke
                        .param
                        .take()
                        .unwrap_or_else(|| (None, std::mem::take(&mut invoke.loose)));
                    invoke.params.push(param);
                }
            }
            // Any other tag is dropped on its own.
            _ => {}
        }
    }

    fn start_block(&mut self, outer: bool, out: &mut String) {
        match &mut self.block {
            Some(block) => block.outer |= outer,
            None => {
                // The words before the block end their line.
                out.push('\n');
                self.block = Some(Block {
                    outer,
                    invoke: None,
                });
            }
        }
    }

    fn end_block(&mut self, out: &mut String) {
        let Some(block) = self.block.take() else {
            return;
        };

        if let Some(invoke) = block.invoke {
            self.call(invoke, out);
        }
    }

    /// Writes a finished call as its command line.
    fn call(&self, mut invoke: Invoke, out: &mut String) {
        if let Some(param) = invoke.param.take() {
            invoke.params.push(param);
        }

        if !invoke.loose.trim().is_empty() {
            let loose = std::mem::take(&mut invoke.loose);
            invoke.params.push((None, loose));
        }

        if !self.translate {
            return;
        }

        match command(&invoke.name, &invoke.params) {
            Some(line) => {
                out.push_str(&line);
                out.push('\n');
            }
            None => log::debug!("planner: dropped a markup call to {:?}", invoke.name),
        }
    }
}

/// Whether `text`, which starts with `<`, opens a markup tag; `None` until
/// enough of it came to tell.
fn opens_tag(text: &str) -> Option<bool> {
    let after = text.strip_prefix('<')?;
    let after = after.strip_prefix('/').unwrap_or(after);
    let first = after.chars().next()?;
    Some(matches!(first, '｜' | '|'))
}

/// An attribute's value in a tag, such as `name` in `invoke name="click"`.
fn attribute(attributes: &str, name: &str) -> Option<String> {
    let mut rest = attributes;

    while let Some(at) = rest.find(name) {
        let before = rest[..at].chars().next_back();
        let after = rest[at + name.len()..].trim_start();
        rest = &rest[at + name.len()..];

        if before.is_some_and(|c| !c.is_whitespace()) {
            continue;
        }

        if let Some(value) = after.strip_prefix('=')
            && let Some((value, _)) = quoted(value.trim_start())
        {
            return Some(value);
        }
    }

    None
}

/// The command line for a markup call, by the planner's verb or the Mac
/// tool's name; `None` when it names neither.
fn command(name: &str, params: &[(Option<String>, String)]) -> Option<String> {
    let name = name.trim().to_lowercase();
    let verb = name.strip_prefix("mac_").unwrap_or(&name);
    // The value of the first of `keys` given, else of a parameter with no name.
    let named = |keys: &[&str]| {
        params
            .iter()
            .find(|(key, _)| key.as_deref().is_some_and(|key| keys.contains(&key)))
            .or_else(|| params.iter().find(|(key, _)| key.is_none()))
            .map(|(_, value)| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    };
    let given = |key: &str| {
        params
            .iter()
            .find(|(name, _)| name.as_deref() == Some(key))
            .map(|(_, value)| value.trim().to_lowercase())
    };
    let spot = |keys: &[&str]| {
        params
            .iter()
            .find(|(key, _)| key.as_deref().is_some_and(|key| keys.contains(&key)))
            .map(|(_, value)| value.trim().trim_matches('"'))
            .filter(|value| !value.is_empty())
            .map(|value| {
                let number = value.trim_start_matches('#');

                if !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) {
                    format!("#{number}")
                } else {
                    quote(value)
                }
            })
    };
    const SPOTS: &[&str] = &["element", "index", "id", "target", "name", "label"];

    let line = match verb {
        "screenshot" => match named(&["looking_for", "what", "focus", "query", "description"]) {
            Some(what) => format!("screenshot {}", quote(&what)),
            None => "screenshot".to_owned(),
        },
        "see" => match named(&["looking_for", "what", "focus", "query", "description"]) {
            Some(what) => format!("see {}", quote(&what)),
            None => "see".to_owned(),
        },
        "page" => "page".to_owned(),
        "look" => match given("find") {
            Some(_) => format!("find {}", quote(&named(&["find"])?)),
            None => "look".to_owned(),
        },
        "find" => format!(
            "find {}",
            quote(&named(&["find", "text", "name", "query"])?)
        ),
        "click" | "double" | "doubleclick" | "rightclick" => {
            let mut line = format!(
                "click {}",
                spot(SPOTS).or_else(|| named(&[]).map(|v| quote(&v)))?
            );

            if verb == "rightclick" || given("button").as_deref() == Some("right") {
                line.push_str(" right");
            }

            if verb.starts_with("double") || given("double").as_deref() == Some("true") {
                line.push_str(" double");
            }

            line
        }
        "type" | "write" => {
            let text = params
                .iter()
                .find(|(key, _)| {
                    matches!(key.as_deref(), Some("text" | "value" | "content") | None)
                })
                .map(|(_, value)| value.as_str())?;

            match spot(SPOTS) {
                Some(at) => format!("type {at} {}", quote(text)),
                None => format!("type {}", quote(text)),
            }
        }
        "key" | "keys" | "press" | "hotkey" => {
            format!("press {}", named(&["keys", "key", "combo", "shortcut"])?)
        }
        "scroll" => {
            let mut line = format!("scroll {}", named(&["direction"])?);

            if let Some(lines) = given("lines").or_else(|| given("amount")) {
                line.push(' ');
                line.push_str(&lines);
            }

            if let Some(at) = spot(SPOTS) {
                line.push(' ');
                line.push_str(&at);
            }

            line
        }
        "open" | "open_url" => {
            format!("open {}", quote(&named(&["target", "app", "url", "name"])?))
        }
        "wait" | "sleep" => format!(
            "wait {}",
            named(&["ms", "milliseconds", "duration", "time"])?
        ),
        "say" => format!(
            "say {}",
            quote(&named(&["text", "line", "message", "words"])?)
        ),
        "done" | "finish" => match named(&["text", "line", "message", "words", "summary"]) {
            Some(said) => format!("done {}", quote(&said)),
            None => "done".to_owned(),
        },
        "task" => format!(
            "task {}",
            quote(&named(&["job", "task", "goal", "request", "text"])?)
        ),
        "run" => format!("run {}", quote(&named(&["command", "cmd", "text"])?)),
        "server" => format!("server {}", quote(&named(&["command", "cmd", "text"])?)),
        "background" | "foreground" => name.to_owned(),
        _ => return None,
    };
    Some(line)
}

/// `text` in double quotes, escaped for the reader, on one line.
fn quote(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    format!("\"{escaped}\"")
}

#[cfg(test)]
#[path = "../../tests/agent_planner_lines.rs"]
mod tests;
