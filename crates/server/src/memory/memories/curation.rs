//! Reads the model's learn answers, renders the prompt profile, and validates merged dates.

use super::{MAX_LEARN_OPS, MAX_NOW, MAX_PROFILE_CHARS, NOW_MARK, NOW_RULE, PROFILE_HEADER, days};
use crate::{
    memory::starters::unfence,
    store::{MemoryRow, Origin, Scope, UNFILED, Validity},
};
use anyhow::{Result, ensure};
use chrono::NaiveDate;
use serde::Deserialize;

pub(super) fn date(text: Option<&str>) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text?.trim(), "%Y-%m-%d").ok()
}

/// Days a model gave, or `None` when it gave neither.
pub(crate) fn validity(from: Option<&str>, until: Option<&str>) -> Option<Validity> {
    let valid = Validity {
        from: date(from),
        until: date(until),
    };
    (valid != Validity::default()).then_some(valid)
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LearnKind {
    Add,
    Update,
    Forget,
}

#[derive(Debug, Deserialize)]
pub(crate) struct LearnOp {
    pub(crate) op: LearnKind,
    #[serde(default)]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) content: Option<String>,
    #[serde(default)]
    pub(crate) valid_from: Option<String>,
    #[serde(default)]
    pub(crate) valid_until: Option<String>,
    #[serde(default)]
    pub(crate) quote: Option<String>,
    /// What the fact is about, such as `project:thingy`; only the memory watcher sets it.
    #[serde(default)]
    pub(crate) scope: Option<String>,
}

impl LearnOp {
    /// The fact to store or update, `None` for a forget or an empty one.
    pub(crate) fn fact(&self) -> Option<&str> {
        if self.op == LearnKind::Forget {
            return None;
        }

        self.content
            .as_deref()
            .map(str::trim)
            .filter(|content| !content.is_empty())
    }

    pub(crate) fn validity(&self) -> Option<Validity> {
        validity(self.valid_from.as_deref(), self.valid_until.as_deref())
    }

    /// Where the fact came from, `reference` naming the chat, email or thread.
    pub(crate) fn origin(&self, reference: &str) -> Origin {
        Origin {
            reference: reference.to_owned(),
            quote: self
                .quote
                .as_deref()
                .map(str::trim)
                .filter(|quote| !quote.is_empty())
                .map(str::to_owned),
        }
    }
}

#[derive(Deserialize)]
pub(super) struct Ops<T> {
    ops: Vec<T>,
}

pub(crate) fn parse_learn_ops(answer: &str) -> Result<Vec<LearnOp>> {
    // serde_json errors name a position, never the input.
    let Ops { ops } = serde_json::from_str::<Ops<LearnOp>>(unfence(answer))?;
    ensure!(ops.len() <= MAX_LEARN_OPS * 2, "too many memory ops");
    Ok(ops.into_iter().take(MAX_LEARN_OPS).collect())
}

/// Whether a fact with days holds on `today`: it has an end and has started.
pub(crate) fn current(valid: &Validity, today: NaiveDate) -> bool {
    valid.until.is_some_and(|until| until >= today) && valid.from.is_none_or(|from| from <= today)
}

/// Categories whose dated facts the profile shows while they hold, such as a stay
/// somewhere; a fact not filed yet may be one of them.
const NOW_CATEGORIES: [&str; 4] = ["place", "plan", "identity", UNFILED];

/// The profile's facts: a few dated ones that hold today, soonest to end first, marked
/// `NOW_MARK`, then the user's other core memories, each with its days.
pub(crate) fn profile_facts(rows: &[MemoryRow], today: NaiveDate) -> Vec<String> {
    let about_user = || rows.iter().filter(|row| row.scope == Scope::User);
    let mut now: Vec<&MemoryRow> = about_user()
        .filter(|row| current(&row.valid, today) && NOW_CATEGORIES.contains(&row.category.as_str()))
        .collect();
    now.sort_by_key(|row| row.valid.until);
    now.truncate(MAX_NOW);

    let core = about_user()
        .filter(|row| row.core && !row.valid.ended(today))
        .filter(|row| !now.iter().any(|shown| shown.id == row.id));
    let now = now
        .iter()
        .map(|row| format!("{}{}{NOW_MARK}", row.content, days(&row.valid)));
    now.chain(core.map(|row| format!("{}{}", row.content, days(&row.valid))))
        .collect()
}

/// Whether `content` names spoken languages (`"speaks ..."`).
pub(crate) fn speaks_language(content: &str) -> bool {
    let content = content.to_lowercase();
    content.starts_with("speaks ") || content.contains(" speaks ")
}

/// The newest memory saying which languages the user speaks.
pub(crate) fn languages(rows: &[MemoryRow], today: NaiveDate) -> Option<&str> {
    rows.iter()
        .filter(|row| row.scope == Scope::User && !row.valid.ended(today))
        .map(|row| row.content.as_str())
        .find(|content| speaks_language(content))
}

/// `profile_facts` cut to `MAX_PROFILE_CHARS`, or `None` when empty.
pub(crate) fn profile(rows: &[MemoryRow], today: NaiveDate) -> Option<String> {
    let facts = profile_facts(rows, today);
    let mut text = String::from(PROFILE_HEADER);
    let mut any = false;

    if facts.iter().any(|fact| fact.ends_with(NOW_MARK)) {
        text.push('\n');
        text.push_str(NOW_RULE);
    }

    for fact in facts {
        let line = format!("\n- {fact}");
        // A fact too long for what is left gives way to shorter ones.
        if text.chars().count() + line.chars().count() > MAX_PROFILE_CHARS {
            continue;
        }

        text.push_str(&line);
        any = true;
    }

    any.then_some(text)
}

/// The days a merge of `rows` gets, never cutting a fact still holding short.
/// `None` refuses merging a lasting fact with a dated one that still holds.
/// A fact that only says when it started, and has started, counts as lasting.
pub(crate) fn merged_days(
    rows: &[&MemoryRow],
    asked: Option<Validity>,
    today: NaiveDate,
) -> Option<Validity> {
    let dated: Vec<&Validity> = rows
        .iter()
        .map(|row| &row.valid)
        .filter(|valid| valid.until.is_some() || valid.from.is_some_and(|from| from > today))
        .collect();
    if dated.iter().all(|valid| valid.ended(today)) {
        return Some(asked.unwrap_or_default());
    }

    if dated.len() < rows.len() {
        return None;
    }

    let from = dated
        .iter()
        .map(|valid| valid.from)
        .collect::<Option<Vec<_>>>();
    let until = dated
        .iter()
        .map(|valid| valid.until)
        .collect::<Option<Vec<_>>>();
    Some(Validity {
        from: from.and_then(|days| days.into_iter().min()),
        until: until.and_then(|days| days.into_iter().max()),
    })
}
