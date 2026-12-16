//! The rows live mode's card shows under a reply: what a tool step found,
//! read from its result, and how far a task with a checklist got.
//! `show_cards` and `show_products` list them outright; a connected app's
//! calendar events and emails are picked out of its result, which keeps the
//! shape of the app's own API.

use crate::chat::{cards, products};
use serde::Serialize;
use serde_json::{Map, Value};

/// What a row is, which picks its detail view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RowKind {
    Event,
    Mail,
    Place,
    Product,
    Other,
}

/// One row: a title, a muted line under it, and what its detail view shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    pub kind: RowKind,
    pub title: String,
    /// The muted line, without the time, which the page writes from `start`.
    pub subtitle: Option<String>,
    /// When it starts and ends: RFC 3339, or a date for a whole day.
    pub start: Option<String>,
    pub end: Option<String>,
    /// The app it came from, as its tool names it, such as `googlecalendar`.
    pub app: Option<String>,
    pub url: Option<String>,
    pub image: Option<String>,
    /// Guests, or who an email is from and to.
    pub people: Vec<String>,
    pub facts: Vec<String>,
}

impl Row {
    pub fn new(kind: RowKind, title: String) -> Self {
        Self {
            kind,
            title,
            subtitle: None,
            start: None,
            end: None,
            app: None,
            url: None,
            image: None,
            people: Vec::new(),
            facts: Vec::new(),
        }
    }
}

/// How far a task with a checklist got: steps done of all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

/// The most rows one result gives.
const MOST: usize = 8;
/// The most guests a row lists.
const MOST_PEOPLE: usize = 12;
/// How deep a result is searched for events and emails.
const DEPTH: usize = 6;

/// The progress a `task_progress` result reports, or None for any other
/// tool or an empty checklist.
pub fn progress_of(name: &str, output: &str) -> Option<Progress> {
    if name != "task_progress" {
        return None;
    }

    let value = serde_json::from_str::<Value>(output).ok()?;
    let steps = value.get("steps")?.as_array()?;
    let done = steps
        .iter()
        .filter(|step| step.get("status").and_then(Value::as_str) == Some("completed"))
        .count();
    (!steps.is_empty()).then_some(Progress {
        done,
        total: steps.len(),
    })
}

/// The rows the result of tool `name` lists, newest first as it gave them.
pub fn of(name: &str, output: &str) -> Vec<Row> {
    let rows = match name {
        "show_cards" => cards::rows(output).unwrap_or_default(),
        "show_products" => products::shown(output)
            .unwrap_or_default()
            .into_iter()
            .map(Row::from)
            .collect(),
        _ => match app_of(name) {
            Some(app) => found(&app, output),
            None => Vec::new(),
        },
    };
    rows.into_iter().take(MOST).collect()
}

/// The app a connected app's tool belongs to: `googlecalendar` for
/// `GOOGLECALENDAR_EVENTS_LIST`. None for Thingy's own tools.
pub fn app_of(name: &str) -> Option<String> {
    let (app, action) = name.split_once('_')?;
    let upper = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    };
    (upper(app) && upper(action)).then(|| app.to_ascii_lowercase())
}

/// Calendar events and emails anywhere in an app's result.
fn found(app: &str, output: &str) -> Vec<Row> {
    let Ok(value) = serde_json::from_str::<Value>(output) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    walk(&value, app, DEPTH, &mut rows);
    rows
}

fn walk(value: &Value, app: &str, depth: usize, rows: &mut Vec<Row>) {
    if rows.len() >= MOST || depth == 0 {
        return;
    }

    match value {
        Value::Array(items) => items.iter().for_each(|v| walk(v, app, depth - 1, rows)),
        Value::Object(object) => match event(object).or_else(|| mail(object, app)) {
            Some(mut row) => {
                row.app = Some(app.to_owned());
                rows.push(row);
            }
            None => object.values().for_each(|v| walk(v, app, depth - 1, rows)),
        },
        // Some apps hand their API's answer back as a string of JSON.
        Value::String(text) if text.trim_start().starts_with(['{', '[']) => {
            if let Ok(inner) = serde_json::from_str::<Value>(text) {
                walk(&inner, app, depth - 1, rows);
            }
        }
        _ => {}
    }
}

fn text<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// A Google Calendar event: a `summary` and a `start` with a `dateTime` or
/// a `date`.
fn event(object: &Map<String, Value>) -> Option<Row> {
    let title = text(object, "summary")?;
    let when = |key: &str| {
        let at = object.get(key)?.as_object()?;
        text(at, "dateTime")
            .or_else(|| text(at, "date"))
            .map(str::to_owned)
    };
    let start = when("start")?;
    let people = object
        .get("attendees")
        .and_then(Value::as_array)
        .map(|guests| {
            guests
                .iter()
                .filter_map(Value::as_object)
                .filter(|g| g.get("self").and_then(Value::as_bool) != Some(true))
                .filter_map(|g| text(g, "displayName").or_else(|| text(g, "email")))
                .map(str::to_owned)
                .take(MOST_PEOPLE)
                .collect()
        })
        .unwrap_or_default();
    let mut row = Row::new(RowKind::Event, title.to_owned());
    row.start = Some(start);
    row.end = when("end");
    row.subtitle = text(object, "location").map(str::to_owned);
    row.url = text(object, "htmlLink")
        .filter(|u| u.starts_with("https://"))
        .map(str::to_owned);
    row.people = people;
    Some(row)
}

/// An email: a `subject` and a sender, as `sender` or `from`.
fn mail(object: &Map<String, Value>, app: &str) -> Option<Row> {
    let title = text(object, "subject")?;
    let from = text(object, "sender")
        .or_else(|| text(object, "from"))
        .or_else(|| {
            let from = object.get("from")?.as_object()?;
            text(from, "name").or_else(|| text(from, "email"))
        })?;
    let mut row = Row::new(RowKind::Mail, title.to_owned());
    row.subtitle = Some(sender_name(from).to_owned());
    row.people = vec![from.to_owned()];
    row.start = text(object, "messageTimestamp")
        .or_else(|| text(object, "date"))
        .or_else(|| text(object, "receivedAt"))
        .map(str::to_owned);
    let thread = text(object, "threadId");

    if app == "gmail"
        && let Some(thread) = thread.filter(|t| t.chars().all(|c| c.is_ascii_alphanumeric()))
    {
        row.url = Some(format!("https://mail.google.com/mail/u/0/#all/{thread}"));
    }

    let preview = object
        .get("preview")
        .and_then(Value::as_object)
        .and_then(|p| text(p, "body"))
        .or_else(|| text(object, "snippet"))
        .or_else(|| text(object, "preview"));

    if let Some(preview) = preview {
        row.facts.push(preview.chars().take(280).collect());
    }

    Some(row)
}

/// `Sam Lee` for `Sam Lee <sam@example.com>`.
fn sender_name(from: &str) -> &str {
    match from.split_once('<') {
        Some((name, _)) if !name.trim().is_empty() => name.trim().trim_matches('"'),
        _ => from,
    }
}

#[cfg(test)]
#[path = "../tests/voice/rows.rs"]
mod tests;
