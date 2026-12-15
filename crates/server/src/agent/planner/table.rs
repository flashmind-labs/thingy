//! The part of a long element list the model reads: the elements that match
//! the user's words or sit near text that does, the focused one, the first
//! controls (usually the toolbar) and those in view, nearest the middle of
//! the screen first, at most `SHOWN` of them, with the lines that hold them.
//! A shorter prompt makes the model's first words come sooner. The numbers
//! stay the list's own, and every element can still be clicked by name;
//! `look more` shows them all.

use std::{
    cmp::Reverse,
    collections::{BTreeSet, HashMap},
};

/// The most elements the model reads from one list.
pub(crate) const SHOWN: usize = 60;
/// The first elements of a list, which are usually its toolbar.
const TOP_LEVEL: usize = 15;
/// Elements sharing one point at least this often are stacked out of view,
/// as the posts scrolled away above a web page are.
const STACKED: usize = 3;
/// Text lines that match the request kept at most.
const MATCHED_TEXT: usize = 30;
/// Lines before and after a matching line whose elements count as near it.
const NEAR_BEFORE: usize = 6;
const NEAR_AFTER: usize = 25;

/// Words that name nothing on a screen.
const STOP: &[&str] = &[
    "the", "and", "you", "can", "could", "please", "this", "that", "these", "those", "with", "for",
    "from", "into", "onto", "open", "click", "press", "type", "then", "now", "here", "there",
    "what", "which", "where", "have", "has", "are", "was", "all", "any", "one", "them", "their",
    "show", "screen", "thingy", "yes", "yeah", "okay", "uh", "um",
];

/// `text` cut to the elements that matter for `goal`, or `None` when the
/// whole list is short enough.
pub(crate) fn relevant(text: &str, goal: &str) -> Option<String> {
    let lines: Vec<Row<'_>> = text.lines().map(Row::new).collect();
    let total = lines.iter().filter(|row| row.number.is_some()).count();

    if total <= SHOWN {
        return None;
    }

    let words = words(goal);
    let hits: Vec<usize> = lines.iter().map(|row| row.hits(&words)).collect();
    let mut scores = vec![0usize; lines.len()];
    let mut points: HashMap<(i32, i32), usize> = HashMap::new();

    for point in lines.iter().filter_map(|row| row.point) {
        *points.entry(point).or_default() += 1;
    }

    let in_view = |row: &Row<'_>| {
        row.point
            .is_some_and(|point| points.get(&point).copied().unwrap_or_default() < STACKED)
    };
    let ys: Vec<i32> = lines
        .iter()
        .filter(|row| in_view(row))
        .filter_map(|row| row.point.map(|(_, y)| y))
        .collect();
    let middle = match (ys.iter().min(), ys.iter().max()) {
        (Some(top), Some(bottom)) => (top + bottom) / 2,
        _ => 0,
    };
    let from_middle = |row: &Row<'_>| match row.point {
        Some((_, y)) if in_view(row) => (y - middle).unsigned_abs(),
        _ => u32::MAX,
    };

    for (at, row) in lines.iter().enumerate() {
        let Some(number) = row.number else {
            continue;
        };

        scores[at] += 10 * hits[at];

        if in_view(row) {
            scores[at] += 6;
        }

        if row.focused {
            scores[at] += 30;
        }

        if usize::try_from(number).is_ok_and(|number| number <= TOP_LEVEL) {
            scores[at] += 8;
        }
    }

    // An element near text that matches, such as the Like button of a post
    // by the person named, counts by the best match near it.
    let mut near_best = vec![0usize; lines.len()];

    for (at, hits) in hits.iter().enumerate().filter(|(_, hits)| **hits > 0) {
        let from = at.saturating_sub(NEAR_BEFORE);
        let to = (at + NEAR_AFTER).min(lines.len() - 1);

        for near in (from..=to).filter(|near| *near != at) {
            near_best[near] = near_best[near].max(*hits);
        }
    }

    for (at, best) in near_best.into_iter().enumerate() {
        if lines[at].number.is_some() {
            scores[at] += 3 * best;
        }
    }

    let mut ranked: Vec<usize> = (0..lines.len())
        .filter(|at| lines[*at].number.is_some())
        .collect();
    ranked.sort_by_key(|at| (Reverse(scores[*at]), from_middle(&lines[*at]), *at));
    let mut kept: BTreeSet<usize> = ranked.into_iter().take(SHOWN).collect();
    let mut matched: Vec<usize> = (0..lines.len())
        .filter(|at| lines[*at].number.is_none() && hits[*at] > 0)
        .collect();
    matched.sort_by_key(|at| (Reverse(hits[*at]), *at));
    kept.extend(matched.into_iter().take(MATCHED_TEXT));

    // The lines that hold each kept line, so the list keeps its shape.
    for at in kept.clone() {
        let mut depth = lines[at].depth;

        for above in (0..at).rev() {
            if depth == 0 {
                break;
            }

            if lines[above].depth < depth {
                kept.insert(above);
                depth = lines[above].depth;
            }
        }
    }

    let mut out: Vec<&str> = kept.into_iter().map(|at| lines[at].line).collect();
    let note = format!(
        "(Showing {SHOWN} of {total} elements, picked by the user's words; write look more \
         for all of them, or find \"words\". Unlisted elements can be clicked by name.)"
    );
    out.push(&note);
    Some(out.join("\n"))
}

/// The words of `goal` that may name something on the screen.
fn words(goal: &str) -> Vec<String> {
    let mut words: Vec<String> = goal
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 3 && !STOP.contains(word))
        .map(str::to_owned)
        .collect();
    words.sort();
    words.dedup();
    words
}

/// One line of the list.
struct Row<'a> {
    line: &'a str,
    depth: usize,
    number: Option<u32>,
    /// Where it is on the screen, as `@734,144` says.
    point: Option<(i32, i32)>,
    focused: bool,
    /// The line in lower case, without its point.
    words: String,
}

impl<'a> Row<'a> {
    fn new(line: &'a str) -> Self {
        let trimmed = line.trim_start();
        let depth = (line.len() - trimmed.len()) / 2;
        let number = trimmed
            .strip_prefix('[')
            .and_then(|rest| rest.split_once(']'))
            .and_then(|(number, _)| number.parse().ok());
        // `@734,144` is where it is, not what it says.
        let (text, point) = match trimmed.rsplit_once(" @") {
            Some((text, point)) => (
                text,
                point
                    .split_once(',')
                    .and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))),
            ),
            None => (trimmed, None),
        };
        Self {
            line,
            depth,
            number,
            point,
            focused: text.ends_with("(focused)"),
            words: text.to_lowercase(),
        }
    }

    /// How many of `words` start a word of this line.
    fn hits(&self, words: &[String]) -> usize {
        let have: Vec<&str> = self
            .words
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();
        words
            .iter()
            .filter(|word| {
                have.iter().any(|have| {
                    have.starts_with(word.as_str()) || word.starts_with(*have) && have.len() >= 4
                })
            })
            .count()
    }
}

#[cfg(test)]
#[path = "../../tests/agent_planner_table.rs"]
mod tests;
