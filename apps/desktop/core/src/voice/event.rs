//! What the bar and the orb hear about live mode (the `live` event), the
//! approvals it shows and the orb's notice card (`notice-card`).

use super::rows::{Progress, Row};
use crate::approvals::{Asking, Decision, Field};
use serde::Serialize;
use thingy_proto::Notice;

/// The most of a notice's text its card is sent; it shows two lines.
const SNIPPET: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LiveEvent {
    View {
        phase: &'static str,
        /// What the user said so far this turn.
        words: String,
        /// The words after `words` that may still change, while the user
        /// may be talking: shown greyed until they settle.
        partial: String,
        /// The start of `partial` that stayed the same as it grew, shown
        /// like settled words.
        steady: String,
        /// Thingy's sentence on screen, and the one before it.
        line: Option<String>,
        prev: Option<String>,
        /// The tool step running.
        step: Option<String>,
        /// The connected app that step uses, such as `googlecalendar`.
        step_app: Option<String>,
        /// The reply's whole text so far, when it comes as a message.
        reply: String,
        /// The reply can hold text that another person shared.
        held: bool,
        /// What the reply's tool steps found.
        rows: Vec<Row>,
        /// How far a task with a checklist got.
        progress: Option<Progress>,
        /// Live mode plays its short sounds.
        sounds: bool,
        /// The microphone sent its first sound, so live mode hears.
        ready: bool,
        /// Whether Thingy's voice is playing, filler or answer.
        speaking: bool,
        pause_sends: bool,
        session: Option<String>,
        /// The voice note's title, when one started live mode.
        title: Option<String>,
        /// Push to talk: nothing listens between holds.
        hold_only: bool,
        /// Option came up and the last words are on their way.
        finishing: bool,
        /// The sheet of what to say is open.
        sheet: bool,
        /// The screen is shared: questions carry pictures of it.
        watching: bool,
        /// The microphone is on.
        hears: bool,
        /// Why live mode does not hear, when it should.
        problem: Option<String>,
    },
    Level {
        level: f32,
    },
    /// Option held in the bar outside live mode: start, finish or throw
    /// away the voice note it records.
    NoteKey {
        step: NoteKey,
    },
    Toast {
        text: String,
        /// It says why something failed, and stays up longer.
        bad: bool,
    },
    /// A pause sends after `ms`, or no longer will.
    Soon {
        ms: Option<u64>,
    },
    /// A spoken message reached `session` and its reply, `run`, started.
    /// The bar follows the run into the chat under the dock.
    Sent {
        session: String,
        text: String,
        run: String,
    },
    Left {
        draft: Option<String>,
        session: Option<String>,
        quiet: bool,
        failure: Option<String>,
    },
    /// The reply waits for the user to allow an action.
    Approval(Waiting),
    /// An approval no longer waits: answered as background work, answered
    /// elsewhere, or left unanswered by a new message.
    Withdrawn {
        query_id: String,
    },
    /// An approval was answered, in the bar or the orb, resuming `run`.
    Answered {
        session: String,
        query_id: String,
        run: String,
        decision: Decision,
    },
}

/// An approval the user answered, and the run the answer resumed.
pub struct Answered {
    pub session: String,
    pub query_id: String,
    pub run: String,
    pub decision: Decision,
}

/// An action waiting for the user's OK while live mode is on, and the chat
/// it is in: the live reply's, or one from background work or another chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Waiting {
    pub session: String,
    pub approval: Asking,
    /// Background work asked it: answered with `answer_work`, and no run
    /// resumes.
    pub work: bool,
}

/// What Option asks of the voice note the bar records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKey {
    /// Held past `HOLD`: start recording.
    Start,
    /// Let go: send what was heard.
    Finish,
    /// Another key went with it: throw the note away.
    Cancel,
}

#[derive(Debug, thiserror::Error)]
#[error("the notice does not contain a pending individual approval")]
pub struct NotWaitingApproval;

impl TryFrom<&Notice> for Waiting {
    type Error = NotWaitingApproval;

    /// The approval `notice` asks for, unless it asks none, is news that
    /// one was resolved, or comes from a group chat, which this app no longer shows.
    fn try_from(notice: &Notice) -> Result<Self, Self::Error> {
        let pending = notice.approval.as_ref().ok_or(NotWaitingApproval)?;

        if notice.changed || notice.group {
            return Err(NotWaitingApproval);
        }

        Ok(Self {
            session: notice.session_id.clone(),
            approval: Asking {
                query_id: pending.query_id.clone(),
                app: pending.approval.app.clone(),
                action: pending.approval.action.clone(),
                fields: pending
                    .approval
                    .fields
                    .iter()
                    .cloned()
                    .map(Field::from)
                    .collect(),
                arguments: pending.approval.arguments.clone(),
            },
            work: pending.run_id.is_empty(),
        })
    }
}

impl Waiting {
    /// What live mode says when it asks.
    pub fn spoken(&self) -> String {
        let action = self.approval.action.trim().to_lowercase();
        format!("I need your OK to {action} in {}.", self.approval.app)
    }
}

/// What the orb's card shows, as the `notice-card` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoticeCard {
    pub id: u64,
    pub title: String,
    pub snippet: String,
}

impl NoticeCard {
    /// The card for `notice`, numbered `id`.
    pub fn of(id: u64, notice: &Notice) -> Self {
        let title = notice.title.trim();
        let body = notice.body.split_whitespace().collect::<Vec<_>>().join(" ");
        let snippet = match body.char_indices().nth(SNIPPET) {
            Some((end, _)) => format!("{}…", body[..end].trim_end()),
            None => body,
        };
        Self {
            id,
            title: if title.is_empty() { "Thingy" } else { title }.to_owned(),
            snippet,
        }
    }
}
