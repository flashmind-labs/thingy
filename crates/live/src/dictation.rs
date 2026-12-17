//! Live dictation: "type ..." or "dictate ..." said in live mode types the
//! words into the field that has the keyboard as they are heard, rather
//! than once the phrase ends. The last word waits until the next comes or
//! the phrase ends, since the transcript may still change it. Words already
//! typed stay typed. Phrases that read like a task, such as "type a reply
//! to Anna", go to the assistant as before. Follows Benson's live
//! dictation (MIT); see THIRD_PARTY_NOTICES.

use crate::{command::normalize, instant::TASK_WORDS};

/// Words that start a dictation, lowercase.
const LEADS: &[&str] = &["type ", "dictate "];
/// Words said before the lead that change nothing.
const POLITE: &[&str] = &["please ", "can you ", "could you "];
/// Fewest words heard before typing starts, unless the phrase ended.
const FIRST_WORDS: usize = 2;
/// Words that make what follows a task: "type hello and press return".
const TASK_JOINS: &[&str] = &[
    " and click ",
    " and press ",
    " and hit ",
    " and open ",
    " then click ",
    " then press ",
];

/// A dictation going on: the words typed so far.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Dictation {
    typed: usize,
}

impl Dictation {
    /// The text to type now, given everything said so far in `said`, with
    /// the phrase over when `last`. `None` when nothing new is ready.
    pub fn update(&mut self, said: &str, last: bool) -> Option<String> {
        let words: Vec<&str> = body(said)?.split_whitespace().collect();
        let ready = match last {
            true => words.len(),
            false if words.len() < FIRST_WORDS && self.typed == 0 => return None,
            false => words.len().saturating_sub(1),
        };

        if ready <= self.typed {
            return None;
        }

        let new = words[self.typed..ready].join(" ");
        let text = match self.typed {
            0 => new,
            _ => format!(" {new}"),
        };
        self.typed = ready;
        Some(text)
    }

    /// Whether any word was typed yet.
    pub fn started(&self) -> bool {
        self.typed > 0
    }
}

/// Whether `said` starts a dictation.
pub fn dictates(said: &str) -> bool {
    body(said).is_some()
}

/// The words to type in `said`, after its lead, when it is a dictation.
fn body(said: &str) -> Option<&str> {
    let mut rest = said.trim_start();

    loop {
        let before = rest.len();

        for polite in POLITE {
            if starts_with_ignore_case(rest, polite) {
                rest = rest[polite.len()..].trim_start();
            }
        }

        if rest.len() == before {
            break;
        }
    }

    let lead = LEADS
        .iter()
        .find(|lead| starts_with_ignore_case(rest, lead))?;
    let body = rest[lead.len()..].trim_start();
    let first = normalize(body.split_whitespace().next()?);
    let lower = format!(" {} ", normalize(body));

    // Quoted text is typed whole by the instant command; task words go to
    // the assistant.
    if body.starts_with(['"', '\u{201c}', '\''])
        || TASK_WORDS.contains(&first.as_str())
        || TASK_JOINS.iter().any(|join| lower.contains(join))
    {
        return None;
    }

    Some(body)
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

#[cfg(test)]
#[path = "tests/dictation.rs"]
mod tests;
