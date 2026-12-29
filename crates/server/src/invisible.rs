//! Characters that nobody sees, or that turn the text around them: another
//! person can hide words for a model in them. They are left out of names, and
//! shown on the cards the user approves.

use std::fmt::Write;

/// `text` with each hidden character written out, such as `<U+202E>`.
pub(crate) fn shown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());

    for (c, hidden) in marked(text) {
        if hidden {
            let _ = write!(out, "<U+{:04X}>", u32::from(c));
        } else {
            out.push(c);
        }
    }

    out
}

/// `text` without its hidden characters.
pub(crate) fn dropped(text: &str) -> String {
    let seen = marked(text).into_iter().filter(|(_, hidden)| !hidden);
    seen.map(|(c, _)| c).collect()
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
