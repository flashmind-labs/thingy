//! The rows live mode's card shows under a reply, and how far a task with a
//! checklist got.

use serde::Serialize;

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
