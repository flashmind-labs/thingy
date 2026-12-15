//! What the planner may close. A key that closes more than the front tab,
//! such as `cmd+q`, needs the user's words for that much. `cmd+w` closes
//! the tab the user named, checked against the front window's title and
//! address, or with no name the front tab once. A bare "close it" right
//! after a turn that closed a tab closes nothing: the planner asks. "Close
//! this tab" always names the front tab.

use crate::protocol::desktop::{KeyPress, Modifier, Tree};

/// Words in a request that name no tab: verbs, pronouns, fillers.
const UNNAMED: &[&str] = &[
    // English
    "a",
    "again",
    "also",
    "and",
    "another",
    "as",
    "else",
    "other",
    "too",
    "well",
    "can",
    "close",
    "could",
    "current",
    "it",
    "just",
    "me",
    "my",
    "now",
    "ok",
    "okay",
    "one",
    "page",
    "please",
    "screen",
    "so",
    "tab",
    "that",
    "the",
    "then",
    "these",
    "this",
    "those",
    "uh",
    "um",
    "yeah",
    "yes",
    "you",
    // Replies and fillers around the request, as in "No, close this tab."
    "actually",
    "hmm",
    "instead",
    "no",
    "nope",
    "not",
    "oh",
    "sorry",
    "wait",
    // Spanish
    "cierra",
    "cierrala",
    "ciérrala",
    "cerrar",
    "el",
    "esa",
    "esas",
    "ese",
    "eso",
    "esta",
    "estas",
    "este",
    "esto",
    "favor",
    "la",
    "lo",
    "mi",
    "pantalla",
    "pestaña",
    "por",
    "vale",
    "y",
    "ya",
    "espera",
    "pues",
    // Dutch
    "de",
    "deze",
    "dit",
    "het",
    "nee",
    "niet",
    "nu",
    "sluit",
    "tabblad",
];

/// Words that point at the tab in front, as in "close this tab".
const FRONT: &[&str] = &[
    "this", "current", "front", "esta", "este", "actual", "deze", "dit", "huidige",
];
/// Words for a tab.
const TAB: &[&str] = &["tab", "pestaña", "tabblad"];

/// Words asking for several tabs.
const SEVERAL: &[&str] = &[
    "all",
    "both",
    "them",
    "tabs",
    "ambas",
    "las",
    "pestañas",
    "todas",
    "alle",
    "beide",
    "tabbladen",
];

/// What the turn knows when a key is about to be pressed.
pub(super) struct Closing<'a> {
    /// What the user said this turn.
    pub words: &'a str,
    /// The screen as the model last saw it.
    pub front: Option<&'a Tree>,
    /// Tabs this turn already closed.
    pub closed: usize,
    /// Whether the turn before this one closed a tab.
    pub closed_before: bool,
}

/// Why `press` may not run now, or `None` when it may.
pub(super) fn refusal(press: &KeyPress, closing: &Closing<'_>) -> Option<String> {
    if let Some(closes) = press.closes_more() {
        return (!closes.asked_in(closing.words)).then(|| {
            format!(
                "refused: {press} {closes}, and the user did not ask for that. Close one tab \
                 with press cmd+w once it is in front, or ask them"
            )
        });
    }

    if !closes_tab(press) {
        return None;
    }

    // "Close this tab" names the front tab, whatever else was said.
    let front_tab = names_front_tab(closing.words);
    let named = if front_tab {
        Vec::new()
    } else {
        named(closing.words)
    };

    if !named.is_empty() {
        let front = front_words(closing.front);
        let shown = named
            .iter()
            .any(|word| front.iter().any(|seen| same(word, seen)));
        return (!shown).then(|| {
            let title = closing
                .front
                .and_then(|tree| tree.window.as_deref())
                .unwrap_or("unknown");
            format!(
                "refused: the front tab is \"{title}\", not what the user named. Bring their \
                 tab to the front first, or say it is already closed"
            )
        });
    }

    if closing.closed == 0 && closing.closed_before && !front_tab {
        return Some(
            "refused: the last request already closed a tab and these words name nothing new. \
             Press nothing; ask the user in one short line which tab they mean"
                .to_owned(),
        );
    }

    if closing.closed > 0 && !several(closing.words) {
        return Some(
            "refused: one tab is closed already and the user asked for one. Write done".to_owned(),
        );
    }

    None
}

/// Whether `press` is `cmd+w`, which closes the front tab.
pub(crate) fn closes_tab(press: &KeyPress) -> bool {
    press.key == "w" && press.modifiers == [Modifier::Command]
}

/// The words of `text`, lowercase.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The words of a request that could name a tab.
fn named(text: &str) -> Vec<String> {
    words(text)
        .into_iter()
        .filter(|word| !UNNAMED.contains(&word.as_str()) && !SEVERAL.contains(&word.as_str()))
        .collect()
}

/// Whether the words point at the front tab, such as "this tab".
fn names_front_tab(text: &str) -> bool {
    let words = words(text);
    let has = |set: &[&str]| words.iter().any(|word| set.contains(&word.as_str()));
    has(FRONT) && has(TAB)
}

fn several(text: &str) -> bool {
    words(text)
        .iter()
        .any(|word| SEVERAL.contains(&word.as_str()))
}

/// The front tab's words: the app, the window title and the address bar.
fn front_words(front: Option<&Tree>) -> Vec<String> {
    let Some(tree) = front else {
        return Vec::new();
    };
    let address = tree
        .text
        .lines()
        .filter(|line| line.to_lowercase().contains("address"))
        .filter_map(|line| line.split_once("value=\"").map(|(_, value)| value))
        .map(|value| value.split('"').next().unwrap_or_default());
    let mut text = format!(
        "{} {}",
        tree.app,
        tree.window.as_deref().unwrap_or_default()
    );

    for value in address {
        text.push(' ');
        text.push_str(value);
    }

    words(&text)
}

/// Whether a named word is a word on the front tab, allowing a plural.
fn same(named: &str, seen: &str) -> bool {
    named == seen
        || (named.chars().count() >= 3 && seen.starts_with(named))
        || (seen.chars().count() >= 3 && named.starts_with(seen))
}

#[cfg(test)]
#[path = "../../tests/agent_planner_guard.rs"]
mod tests;
