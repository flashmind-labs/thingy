//! Finds the formulas of a message before a Markdown parser reads it. The parser
//! knows only `$x$` and `$$x$$`, and takes some prices for them.

use std::{borrow::Cow, collections::HashMap, ops::Range};

/// A message as the Markdown parser has to read it for its formulas.
pub struct Formulas<'a> {
    /// Its text with `\(x\)` written as `$x$`, `\[x\]` as `$$x$$`, and dollars that are
    /// prices escaped. Code spans and fenced blocks stay as they are.
    pub text: Cow<'a, str>,
    edits: Vec<Edit>,
}

/// A place where the text differs from the message.
struct Edit {
    /// In the message.
    was: Range<usize>,
    /// In the text.
    is: Range<usize>,
}

impl<'a> Formulas<'a> {
    /// Takes a time linear in the message, whatever it holds.
    pub fn new(message: &'a str) -> Self {
        if !message.contains(['$', '\\']) {
            return Self {
                text: message.into(),
                edits: Vec::new(),
            };
        }

        let mut text = String::with_capacity(message.len());
        let mut edits = Vec::new();
        let mut copied = 0;

        for (was, written) in rewrites(message) {
            text.push_str(&message[copied..was.start]);
            copied = was.end;
            let start = text.len();
            text.push_str(written);
            edits.push(Edit {
                was,
                is: start..text.len(),
            });
        }

        text.push_str(&message[copied..]);
        Self {
            text: text.into(),
            edits,
        }
    }

    /// Where in the message `range` of the text comes from.
    pub fn in_message(&self, range: Range<usize>) -> Range<usize> {
        let place = |at: usize| {
            let next = self.edits.partition_point(|edit| edit.is.start <= at);
            let Some(edit) = next.checked_sub(1).map(|last| &self.edits[last]) else {
                return at;
            };

            match at.checked_sub(edit.is.end) {
                Some(after) => edit.was.end + after,
                None => edit.was.start,
            }
        };
        place(range.start)..place(range.end)
    }
}

/// What to write in place of parts of `message`, in their order.
fn rewrites(message: &str) -> Vec<(Range<usize>, &'static str)> {
    let mut edits = Vec::new();
    let mut fenced: Option<Fence> = None;
    // Display math may span lines, so the open delimiter carries over.
    let mut open: Option<&'static str> = None;
    let mut start = 0;

    for line in message.split_inclusive('\n') {
        let at = start;
        start += line.len();

        if let Some(fence) = &fenced {
            if fence.closed_by(line) {
                fenced = None;
            }

            continue;
        }

        if open.is_none()
            && let Some(fence) = Fence::open(line)
        {
            fenced = Some(fence);
            continue;
        }

        rewrite_line(line, at, &mut open, &mut edits);
    }

    edits
}

/// The rewrites of `line`, which is at `at` in the message. `open` is what closes the
/// formula that goes on from line to line.
fn rewrite_line(
    line: &str,
    at: usize,
    open: &mut Option<&'static str>,
    edits: &mut Vec<(Range<usize>, &'static str)>,
) {
    let spans = code_spans(line);
    let bytes = line.as_bytes();
    let mut from = 0;

    while from < line.len() {
        if let Some(close) = *open {
            let Some(end) = line[from..].find(close).map(|n| from + n) else {
                return;
            };
            let dollars = if close == "\\)" { "$" } else { "$$" };
            edits.push((at + end..at + end + close.len(), dollars));
            *open = None;
            from = end + close.len();
            continue;
        }

        let next = (from..line.len()).find(|&i| match bytes[i] {
            b'`' => true,
            b'\\' => matches!(bytes.get(i + 1), Some(b'(' | b'[')),
            _ => false,
        });
        let end = next.unwrap_or(line.len());
        escape_prices(&line[from..end], at + from, edits);

        let Some(token) = next else {
            return;
        };

        if bytes[token] == b'`' {
            // A run is there: nothing before `from` ends inside one.
            from = spans
                .binary_search_by_key(&token, |(start, _)| *start)
                .map_or(token + 1, |span| spans[span].1);
            continue;
        }

        let (dollars, close) = match bytes[token + 1] {
            b'(' => ("$", "\\)"),
            _ => ("$$", "\\]"),
        };
        edits.push((at + token..at + token + 2, dollars));
        *open = Some(close);
        from = token + 2;
    }
}

/// The start of each run of backticks in `line`, in order, and where it leads: past the code span it opens,
/// which the next run of exactly as many closes. Without one the backticks are plain text,
/// and it leads past them.
fn code_spans(line: &str) -> Vec<(usize, usize)> {
    let bytes = line.as_bytes();
    let mut runs = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        let ticks = bytes[i..].iter().take_while(|&&b| b == b'`').count();

        if ticks > 0 {
            runs.push((i, ticks));
        }

        i += ticks.max(1);
    }

    let mut closes = HashMap::new();

    let mut spans: Vec<_> = runs
        .into_iter()
        .rev()
        .map(|(start, ticks)| {
            let end = start + ticks;
            (start, closes.insert(ticks, end).unwrap_or(end))
        })
        .collect();
    spans.reverse();
    spans
}

/// Pairs single dollars the way Pandoc does and escapes the ones left over,
/// so "$4,957 of which $85" stays text. An opening `$` has no space after
/// it; a closing one has no space before it and no digit after it. `text` is at
/// `start` in the message.
fn escape_prices(text: &str, start: usize, edits: &mut Vec<(Range<usize>, &'static str)>) {
    let bytes = text.as_bytes();
    let at = |i: usize| bytes.get(i).copied();
    // Lone dollars only: `\$` is already text and `$$` is display math.
    let mut dollars = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'$' if at(i + 1) == Some(b'$') => i += 1,
            b'$' => dollars.push(i),
            _ => {}
        }
        i += 1;
    }

    let opens = |i: usize| at(i + 1).is_some_and(|c| !c.is_ascii_whitespace());
    let closes = |i: usize| {
        i > 0
            && !bytes[i - 1].is_ascii_whitespace()
            && !at(i + 1).is_some_and(|c| c.is_ascii_digit())
    };
    // For each dollar, the first after it that closes.
    let mut closing = vec![None; dollars.len()];
    let mut next = None;

    for (k, &dollar) in dollars.iter().enumerate().rev() {
        closing[k] = next;

        if closes(dollar) {
            next = Some(k);
        }
    }

    let mut k = 0;

    while let Some(&dollar) = dollars.get(k) {
        match closing[k] {
            Some(close) if opens(dollar) => k = close + 1,
            _ => {
                edits.push((start + dollar..start + dollar, "\\"));
                k += 1;
            }
        }
    }
}

/// The line that opens a fenced code block.
pub struct Fence<'a> {
    /// The fence's character, a backtick or a tilde.
    mark: u8,
    /// How many of it, at least three.
    len: usize,
    /// What follows the fence on its line.
    info: &'a str,
}

impl<'a> Fence<'a> {
    /// The fence `line` opens with, past any indent or blockquote markers.
    pub fn open(line: &'a str) -> Option<Self> {
        let line = line.trim_start_matches([' ', '\t', '>']);
        let mark = *line.as_bytes().first()?;

        if mark != b'`' && mark != b'~' {
            return None;
        }

        let len = line.bytes().take_while(|&b| b == mark).count();
        let info = &line[len..];
        // A backtick fence's info string may not hold a backtick.
        if len < 3 || (mark == b'`' && info.contains('`')) {
            return None;
        }

        Some(Self { mark, len, info })
    }

    /// Whether `line` closes this fence: as many of the same character or
    /// more, and nothing after them.
    pub fn closed_by(&self, line: &str) -> bool {
        Fence::open(line).is_some_and(|close| {
            close.mark == self.mark && close.len >= self.len && close.info.trim().is_empty()
        })
    }
}
