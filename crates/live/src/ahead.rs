//! Acting before the user finishes: while they talk, each clause of what
//! they say that is whole and an instant command runs at once, in order,
//! while live mode keeps listening. "Open the calculator, then open Notes,
//! then ..." opens the calculator as "then" is heard. A clause that is not
//! an instant command, and every clause after it, waits for the end of the
//! turn and goes as before, so nothing that may need the user's OK runs
//! early. A correction ("no wait", "I mean", "stop") drops the clauses that
//! have not run yet, and the end of the turn sends the whole of what was
//! said with what already ran.
//!
//! The idea of running each finished clause as it is heard follows
//! Swooplet's; none of its code is used.

use crate::{
    command::{normalize, stops_at_once, stops_turn},
    dictation::dictates,
    instant::runs_ahead,
};

/// Words that join one step to the next, normalized, longest first so
/// "and then" wins over "then". "next" and "entonces" are left out: "next
/// tab" is a command and "entonces" mostly means "so".
const THEN: &[&str] = &[
    "and after that",
    "después de eso",
    "despues de eso",
    "a continuación",
    "a continuacion",
    "and then",
    "after that",
    "y luego",
    "y después",
    "y despues",
    "then",
    "luego",
    "después",
    "despues",
];

/// Words that take back what was just said, normalized.
const CORRECTIONS: &[&str] = &[
    "no wait",
    "wait no",
    "no no",
    "i mean",
    "i meant",
    "actually",
    "scratch that",
    "instead",
    "not that",
    "no espera",
    "espera no",
    "quiero decir",
    "mejor",
    "en vez de",
    "en lugar de",
    "digo",
    "perdón",
    "perdon",
];

/// One clause of what was said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clause<'a> {
    pub text: &'a str,
    /// Whether it is whole: a joining word or the end of a sentence came
    /// after it.
    pub closed: bool,
}

/// The clauses of `text`, split where a joining word ("then", "y luego")
/// or the end of a sentence comes. The last is open unless the text ends
/// a sentence.
pub fn clauses(text: &str) -> Vec<Clause<'_>> {
    let words = words_at(text);
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut i = 0;

    while i < words.len() {
        // A joining word ends the clause before it and starts the next.
        if let Some(len) = joins_at(&words, i) {
            if let Some(from) = start.take() {
                out.push(clause(text, from, words[i].0, true));
            }

            i += len;
            continue;
        }

        let (at, word) = words[i];
        let from = *start.get_or_insert(at);

        if ends_sentence(word) {
            out.push(clause(text, from, at + word.len(), true));
            start = None;
        }

        i += 1;
    }

    if let Some(from) = start {
        out.push(clause(text, from, text.len(), false));
    }

    out.retain(|c| !c.text.is_empty());
    out
}

/// How a correction takes back what was said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Correction {
    /// "no wait", "I mean": something else goes instead.
    Replace,
    /// "stop", "cancel": nothing more.
    Stop,
}

/// The correction `clause` makes, when it makes one.
pub fn correction(clause: &str) -> Option<Correction> {
    if stops_turn(clause) || stops_at_once(clause) {
        return Some(Correction::Stop);
    }

    let words = format!(" {} ", normalize(clause));
    CORRECTIONS
        .iter()
        .any(|phrase| words.contains(&format!(" {phrase} ")))
        .then_some(Correction::Replace)
}

/// The clauses of one turn sent ahead of its end.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Ahead {
    /// Clauses sent ahead, in order.
    sent: Vec<String>,
    /// Nothing more runs ahead in this turn: a clause could not, or the
    /// user corrected themselves.
    held: bool,
    corrected: Option<Correction>,
}

/// What hearing more words does to the clauses sent ahead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Heard {
    /// Run these clauses now, in order.
    Run(Vec<String>),
    /// The user corrected themselves: drop what has not run yet.
    Retract(Correction),
}

impl Ahead {
    /// Takes `said`, all the words of the turn so far, and says what runs
    /// now.
    pub(crate) fn hear(&mut self, said: &str) -> Heard {
        if self.corrected.is_some() {
            return Heard::Run(Vec::new());
        }

        let clauses = clauses(said);
        // A clause already sent that the transcript heard again otherwise
        // is a correction too: what runs may not be what was said.
        let revised = self
            .sent
            .iter()
            .enumerate()
            .any(|(i, sent)| clauses.get(i).is_none_or(|c| !same_words(c.text, sent)));
        let corrected = clauses
            .iter()
            .skip(self.sent.len())
            .find_map(|c| correction(c.text));

        if let Some(correction) = corrected.or(revised.then_some(Correction::Replace)) {
            self.held = true;

            // With nothing sent there is nothing to take back.
            if self.sent.is_empty() {
                return Heard::Run(Vec::new());
            }

            self.corrected = Some(correction);
            return Heard::Retract(correction);
        }

        let mut run = Vec::new();

        for clause in clauses.iter().skip(self.sent.len()) {
            if self.held || !clause.closed {
                break;
            }

            // A dictation types as it is heard, and something else waits:
            // it and all after it go at the end, in order.
            if dictates(clause.text) || !runs_ahead(clause.text) {
                self.held = true;
                break;
            }

            self.sent.push(clause.text.to_owned());
            run.push(clause.text.to_owned());
        }

        Heard::Run(run)
    }

    /// Nothing more runs ahead in this turn, such as one that carries words
    /// said before it.
    pub(crate) fn hold(&mut self) {
        self.held = true;
    }

    /// Whether any clause of this turn went ahead.
    #[cfg(test)]
    pub(crate) fn any(&self) -> bool {
        !self.sent.is_empty()
    }

    /// A new turn starts.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

/// What the end of a turn sends, once the clauses sent ahead ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rest {
    /// Everything said already ran.
    Nothing,
    /// The user stopped: nothing more goes.
    Stopped,
    /// This goes as the message.
    Send(String),
}

/// What is left to send of `said`, the whole turn, once the clauses in
/// `done` ran ahead of its end. `corrected` says how the user took back
/// what was said, when they did. After a correction the whole turn goes,
/// with what already ran, so the assistant can set it right.
pub fn rest(said: &str, done: &[String], corrected: Option<Correction>) -> Rest {
    let said = said.trim();

    if done.is_empty() {
        return match said.is_empty() {
            true => Rest::Nothing,
            false => Rest::Send(said.to_owned()),
        };
    }

    if corrected == Some(Correction::Stop) {
        return Rest::Stopped;
    }

    let clauses = clauses(said);
    let matched = done
        .iter()
        .zip(&clauses)
        .take_while(|(done, clause)| same_words(clause.text, done))
        .count();
    let left = clauses
        .get(matched)
        .map_or("", |first| &said[offset(said, first.text)..]);

    if matched == done.len() && corrected.is_none() {
        let left = left.trim();

        return match left {
            "" => Rest::Nothing,
            left if correction(left) == Some(Correction::Stop) => Rest::Stopped,
            left => Rest::Send(left.to_owned()),
        };
    }

    Rest::Send(format!(
        "{said}\n\n(Already done while I was speaking: {}.)",
        done.join("; ")
    ))
}

/// Each word of `text` with where it starts.
fn words_at(text: &str) -> Vec<(usize, &str)> {
    text.split_whitespace()
        .map(|word| (offset(text, word), word))
        .collect()
}

/// Where `part`, a slice of `text`, starts in it.
fn offset(text: &str, part: &str) -> usize {
    part.as_ptr() as usize - text.as_ptr() as usize
}

/// How many words a joining word takes at `i`, when one starts there.
fn joins_at(words: &[(usize, &str)], i: usize) -> Option<usize> {
    THEN.iter().find_map(|phrase| {
        let len = phrase.split(' ').count();
        let said = words.get(i..i + len)?;
        let said: Vec<String> = said.iter().map(|(_, w)| normalize(w)).collect();
        // A joining word ends its own clause too: "then." does not join.
        let last = said.len() - 1;
        let ends = ends_sentence(words[i + last].1);
        (said.join(" ") == *phrase && !ends).then_some(len)
    })
}

fn ends_sentence(word: &str) -> bool {
    word.trim_end_matches(['"', '\'', ')', '\u{201d}'])
        .ends_with(['.', '!', '?', ';', '。'])
}

/// The clause of `text` from `from` to `to`, without the commas and
/// spaces around it.
fn clause(text: &str, from: usize, to: usize, closed: bool) -> Clause<'_> {
    let text = text[from..to].trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';'));
    Clause { text, closed }
}

/// Whether `a` and `b` are the same words, whatever their case and
/// punctuation.
fn same_words(a: &str, b: &str) -> bool {
    normalize(a) == normalize(b)
}

#[cfg(test)]
#[path = "tests/ahead.rs"]
mod tests;
