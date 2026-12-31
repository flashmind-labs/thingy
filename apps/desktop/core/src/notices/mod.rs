//! Notices the server pushes, without the notifications that show them:
//! what a click on one opens, the question it asks, and the questions
//! background work asks (`work`).

pub mod work;

use crate::{center::CenterTarget, chat::alerts::AlertView};
use serde::{Deserialize, Serialize};
use thingy_proto::Notice;
use uuid::Uuid;

/// Why a chat waits on the user, for the in-app notifications bell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitingReason {
    Approval,
    Input,
    Secret,
}

/// The reason `notice` asks the user to act in a chat; `None` for alerts,
/// resolved questions, or notices without a chat id.
pub fn waiting_reason(notice: &Notice) -> Option<WaitingReason> {
    if notice.changed || notice.group || notice.session_id.is_empty() {
        return None;
    }

    if notice.approval.is_some() {
        return Some(WaitingReason::Approval);
    }

    if notice.waiting {
        return Some(if notice.title == "Secret needed" {
            WaitingReason::Secret
        } else {
            WaitingReason::Input
        });
    }

    None
}

/// What Allow and Deny on a notice answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    /// A turn in chat `session` waits on it.
    Turn { session: String, query_id: String },
    /// Background work in chat `session` asked it.
    Work { session: String, query_id: String },
}

/// What a click or a button on a shown notification acts on. It goes inside
/// the notification, so an app that started after it was shown can read it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Click {
    pub session: String,
    pub target: CenterTarget,
    pub ask: Option<Ask>,
}

/// How the server ends the action of a card whose text can be someone else's:
/// from a chat another person shared, or from what started the run.
const FROM_OTHERS: [&str; 2] = [" from a shared chat", " from an outside event"];

/// The question `notice` asks, if it asks one that a notification can answer.
pub fn ask(notice: &Notice) -> Option<Ask> {
    let pending = notice.approval.as_ref()?;
    // A resolved question is news that it stopped waiting, not a question.
    // Group chats were removed, so a server that still has them asks nothing.
    if notice.changed || notice.group {
        return None;
    }

    // A notification cuts long text, and this one can be another person's: only
    // the chat, which shows all of it, allows it.
    let action = &pending.approval.action;

    if FROM_OTHERS.iter().any(|ending| action.ends_with(ending)) {
        return None;
    }

    let query_id = pending.query_id.clone();
    let session = notice.session_id.clone();
    Some(if pending.run_id.is_empty() {
        Ask::Work { session, query_id }
    } else {
        Ask::Turn { session, query_id }
    })
}

/// What a click on `notice` opens.
pub fn click_target(notice: &Notice) -> CenterTarget {
    if let Ok(session) = Uuid::parse_str(&notice.session_id) {
        return CenterTarget::Chat {
            session: Some(session),
            bot_id: None,
            panel: None,
            code: None,
        };
    }
    // An app that lost its login: Apps is where it signs in again.
    if notice.app.is_some() {
        return CenterTarget::Apps;
    }

    // News in no chat, such as a server that asks for a shared chat, waits there.
    CenterTarget::Notice { session: None }
}

/// What a click on `notice`, an alert the assistant raised on its own,
/// opens: the notifications pane.
pub fn alert_target(notice: &Notice) -> CenterTarget {
    let session = Uuid::parse_str(&notice.session_id).ok();
    CenterTarget::Notice { session }
}

/// Whether `notice` could be an alert the assistant raised on its own.
/// Approvals and waiting-for-input prompts belong to a live chat and go
/// straight to an OS notification without checking the alerts list.
pub fn may_be_alert(notice: &Notice) -> bool {
    notice.approval.is_none() && !notice.waiting && Uuid::parse_str(&notice.session_id).is_ok()
}

/// Whether `notice` is about one of `alerts`.
pub fn is_alert(alerts: Option<&[AlertView]>, notice: &Notice) -> bool {
    alerts.is_some_and(|alerts| {
        alerts
            .iter()
            .any(|alert| alert.session_id.to_string() == notice.session_id)
    })
}

#[cfg(test)]
#[path = "../tests/notices.rs"]
mod tests;
