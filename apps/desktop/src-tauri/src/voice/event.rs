//! The `live` event: what the bar and the orb hear about live mode.

use super::{
    Waiting,
    rows::{Progress, Row},
};
use crate::thingy::Decision;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum LiveEvent {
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
    },
    Level {
        level: f32,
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

#[cfg(test)]
#[path = "../tests/voice_event.rs"]
mod tests;
