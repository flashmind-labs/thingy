//! Approvals as the windows show and answer them: the action waiting for
//! the user's OK and the answer given.

use serde::{Deserialize, Serialize};
use thingy_proto::{ApprovalDecision, ApprovalField, EmailRef};

/// The user's answer to an approval card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Allow,
    Always,
    Deny,
    /// Allow, and the same action for the rest of the chat.
    Session,
}

impl Decision {
    /// Whether it also allows the action for the rest of the chat.
    pub fn for_session(self) -> bool {
        matches!(self, Self::Session)
    }
}

impl From<Decision> for ApprovalDecision {
    fn from(d: Decision) -> Self {
        match d {
            Decision::Allow | Decision::Session => Self::Allow {},
            Decision::Always => Self::Always {},
            Decision::Deny => Self::Deny {},
        }
    }
}

/// An action waiting for the user's OK, as the orb shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Asking {
    pub query_id: String,
    pub app: String,
    pub action: String,
    pub fields: Vec<Field>,
    /// Every argument the call sends, as JSON with secrets masked; empty when unknown.
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Field {
    pub label: String,
    pub value: String,
    /// Which of the action's items this field describes, from 1; `None` for the card.
    pub item: Option<u32>,
    /// The email this field's item is, which the reader opens; `None` for anything else.
    pub email: Option<EmailRef>,
}

impl From<ApprovalField> for Field {
    fn from(f: ApprovalField) -> Self {
        Self {
            label: f.label,
            value: f.value,
            item: f.item,
            email: f.email,
        }
    }
}

#[cfg(test)]
#[path = "tests/approvals.rs"]
mod tests;
