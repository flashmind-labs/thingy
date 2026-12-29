//! Characters that nobody sees, or that turn the text around them: another
//! person can hide words for a model in them. They are left out of names and shared
//! messages, and shown on the cards the user approves.

use crate::agent::shared_chat::is_line_break;
use std::fmt::Write;

/// How many line breaks may follow each other in a text for the user to read:
/// two empty lines.
const LINE_BREAKS: usize = 3;
/// From how many columns on blanks could be there to push text out of view.
/// Deeply indented code stays below it.
const WIDE: usize = 40;
const TAB_COLUMNS: usize = 4;

/// `text` with what does not show written out: each hidden character, such as
/// `<U+202E>`, and a long run of blanks and hidden characters by its size, such as
/// `<12 line breaks and 40 spaces>`. Where the text itself has what reads like such
/// a note, its `<` is written as `<U+003C>`, so every note is the server's.
pub(crate) fn shown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<(char, bool)> = marked(text)
        .into_iter()
        .map(|(c, hidden)| (c, hidden || may_draw_nothing(c)))
        .collect();
    let mut rest = chars.as_slice();

    while !rest.is_empty() {
        let unseen = rest
            .iter()
            .take_while(|(c, hidden)| *hidden || is_blank(*c))
            .count();
        let (run, after) = rest.split_at(unseen.max(1));

        if let Some(note) = long_run(run) {
            out.push_str(&note);
        } else {
            for &(c, hidden) in run {
                if hidden || (c == '<' && reads_like_a_note(after)) {
                    let _ = write!(out, "<U+{:04X}>", u32::from(c));
                } else {
                    out.push(c);
                }
            }
        }

        rest = after;
    }

    out
}

/// The first `chars` characters of `text` as [`shown`] writes them, with a note when that is
/// not all.
pub(crate) fn start(text: &str, chars: usize) -> String {
    let count = text.chars().count();

    if count <= chars {
        return shown(text);
    }

    let kept: String = text.chars().take(chars).collect();
    format!(
        "{} <{} characters after this are not shown>",
        shown(&kept),
        count - chars
    )
}

/// The last `chars` characters of `text`, as [`start`] gives the first.
pub(crate) fn end(text: &str, chars: usize) -> String {
    let count = text.chars().count();

    if count <= chars {
        return shown(text);
    }

    let kept: String = text.chars().skip(count - chars).collect();
    format!(
        "<{} characters before this are not shown> {}",
        count - chars,
        shown(&kept)
    )
}

/// What stands for `run`, which holds only blanks and hidden characters, when it is
/// long.
fn long_run(run: &[(char, bool)]) -> Option<String> {
    let (mut breaks, mut spaces, mut hiding, mut columns) = (0, 0, 0, 0);
    let mut before = None;

    for &(c, _) in run {
        if is_line_break(c) {
            // The two characters that end a line on Windows are one break.
            breaks += usize::from((before, c) != (Some('\r'), '\n'));
        } else if is_blank(c) {
            spaces += 1;
            columns += if c == '\t' { TAB_COLUMNS } else { 1 };
        } else {
            hiding += 1;
            columns += 1;
        }

        before = Some(c);
    }

    if breaks <= LINE_BREAKS && columns < WIDE {
        return None;
    }

    let counts = [
        (breaks, "line break"),
        (spaces, "space"),
        (hiding, "hidden character"),
    ];
    let counts: Vec<String> = counts
        .iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, what)| format!("{count} {what}{}", if *count == 1 { "" } else { "s" }))
        .collect();
    Some(format!("<{}>", counts.join(" and ")))
}

/// Whether `after`, what follows a `<`, makes it read as a note of `shown`: a number
/// and words, or a character's code, up to a `>`.
fn reads_like_a_note(after: &[(char, bool)]) -> bool {
    let mut inside = after.iter().map(|(c, _)| *c);
    let is_code = match inside.next() {
        Some('U' | 'u') => inside.next() == Some('+'),
        Some(c) if c.is_numeric() => false,
        _ => return false,
    };
    let mut has_words = false;

    // It stops at the first character that no note has, so a text of many `<` is
    // read quickly.
    for c in inside {
        match c {
            '>' => return is_code || has_words,
            c if is_blank(c) => has_words = true,
            c if c.is_alphanumeric() => {}
            _ => return false,
        }
    }

    false
}

/// Whether some fonts draw `c` as nothing: the null note head, and characters for private
/// use, which mean something only in one font.
fn may_draw_nothing(c: char) -> bool {
    matches!(
        c,
        '\u{1D159}'
            | '\u{E000}'..='\u{F8FF}'
            | '\u{F0000}'..='\u{FFFFD}'
            | '\u{100000}'..='\u{10FFFD}'
    )
}

/// Whether `c` takes up room and draws nothing.
fn is_blank(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '\u{115F}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{FFA0}'
        )
}

/// `text` without its hidden characters.
pub(crate) fn dropped(text: &str) -> String {
    let seen = marked(text).into_iter().filter(|(_, hidden)| !hidden);
    seen.map(|(c, _)| c).collect()
}

/// `text` for a message that another person wrote: without its hidden characters, and those that
/// some fonts draw as nothing. A character that ends a line becomes a line feed.
pub(crate) fn message(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace(is_line_break, "\n");
    let seen = marked(&text).into_iter().filter(|(_, hidden)| !hidden);
    seen.map(|(c, _)| c)
        .filter(|c| !may_draw_nothing(*c))
        .collect()
}

/// The characters of `text`, each with whether it is hidden. One that a script
/// or an emoji needs in its place is not. Line feeds and tabs are not either.
fn marked(text: &str) -> Vec<(char, bool)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<(char, bool)> = Vec::with_capacity(chars.len());

    while out.len() < chars.len() {
        let at = out.len();

        if let Some(length) = flag(&chars[at..]) {
            out.extend(chars[at..at + length].iter().map(|c| (*c, false)));
            continue;
        }

        let c = chars[at];
        // Only one in its place counts as what comes before the next.
        let before = |back: usize| {
            let (c, hidden) = *out.get(at.checked_sub(back)?)?;
            (!hidden).then_some(c)
        };
        let belongs = match c {
            '\n' | '\t' => true,
            '\u{200C}' | '\u{200D}' => {
                let emoji = c == '\u{200D}'
                    && chars.get(at + 1).copied().is_some_and(is_symbol)
                    && match before(1) {
                        Some('\u{FE0F}') => before(2).is_some_and(is_symbol),
                        Some(c) => is_symbol(c),
                        None => false,
                    };
                emoji || before(1).is_some_and(joins)
            }
            '\u{FE0E}' | '\u{FE0F}' => before(1)
                .is_some_and(|c| is_symbol(c) || c.is_ascii_digit() || matches!(c, '#' | '*')),
            '\u{180B}'..='\u{180F}' => before(1).is_some_and(is_mongolian),
            _ => !is_hidden(c),
        };
        out.push((c, !belongs));
    }

    out
}

/// How many characters the flag of England, Scotland or Wales takes at the start
/// of `chars`: the only emoji that are spelled with tag characters.
fn flag(chars: &[char]) -> Option<usize> {
    ["gbeng", "gbsct", "gbwls"].iter().find_map(|place| {
        let tags = place
            .chars()
            .filter_map(|c| char::from_u32(0xE0000 + u32::from(c)));
        let spelled = std::iter::once('\u{1F3F4}')
            .chain(tags)
            .chain(['\u{E007F}']);
        let length = place.len() + 2;
        chars
            .get(..length)
            .is_some_and(|start| start.iter().copied().eq(spelled))
            .then_some(length)
    })
}

/// Whether `c` does not show or turns the text, whatever is around it: Unicode's
/// default-ignorable characters, controls, line separators, and the few others
/// that draw nothing.
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFFB}'
                | '\u{13430}'..='\u{1343F}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

/// Whether `c` can be an emoji, or a part of one.
fn is_symbol(c: char) -> bool {
    matches!(
        c,
        '\u{00A9}'
            | '\u{00AE}'
            | '\u{203C}'
            | '\u{2049}'
            | '\u{2122}'
            | '\u{2139}'
            | '\u{2190}'..='\u{21FF}'
            | '\u{2300}'..='\u{23FF}'
            | '\u{24C2}'
            | '\u{25A0}'..='\u{27BF}'
            | '\u{2934}'..='\u{2935}'
            | '\u{2B00}'..='\u{2BFF}'
            | '\u{3030}'
            | '\u{303D}'
            | '\u{3297}'
            | '\u{3299}'
            | '\u{1F000}'..='\u{1FAFF}'
    )
}

/// Whether `c` is of a script that joins its letters, where a joiner after one
/// changes how the word is written: Arabic and its relatives, the scripts of
/// India and South-East Asia, Mongolian and Adlam.
fn joins(c: char) -> bool {
    matches!(
        c,
        '\u{0600}'..='\u{08FF}'
            | '\u{0900}'..='\u{0DFF}'
            | '\u{0F00}'..='\u{109F}'
            | '\u{1700}'..='\u{18AF}'
            | '\u{1900}'..='\u{1CFF}'
            | '\u{A800}'..='\u{ABFF}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFC}'
            | '\u{10A00}'..='\u{10FFF}'
            | '\u{11000}'..='\u{11FFF}'
            | '\u{1E900}'..='\u{1E95F}'
    )
}

fn is_mongolian(c: char) -> bool {
    matches!(c, '\u{1820}'..='\u{18AA}')
}
