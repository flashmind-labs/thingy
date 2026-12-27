//! Sending what was said and following the reply: how its stream ended,
//! and repeating it.

use super::{
    Voice,
    event::LiveEvent,
    news::{self, Heard, RunNews},
    reader::{Feed, Voiced},
};
use crate::{
    desktop::sharing::Sharing,
    thingy::{Failure, Listener, LiveAsk, RunSink, Sent},
};
use std::sync::Arc;
use thingy_live::{Input, Phase, Reading};
use thingy_proto::LiveSource;
use uuid::Uuid;

const NOT_SENT: &str = "Could not send";
const NOT_SEEN: &str = "Thingy could not see your screen. Try again in a moment.";
const NO_ANSWER: &str = "Thingy could not answer";

/// How a reply's stream ended.
#[derive(Debug, Default)]
pub(super) struct Outcome {
    pub(super) started: bool,
    pub(super) failed: Option<Failure>,
    pub(super) status: Option<String>,
    pub(super) asked: bool,
}

impl Outcome {
    /// Whether the run stopped on an approval.
    fn waits(&self) -> bool {
        match self.status.as_deref() {
            Some(status) => status == "waiting",
            None => self.asked && self.failed.is_none(),
        }
    }

    fn ok(&self) -> bool {
        self.failed.is_none()
            && (self.waits() || matches!(self.status.as_deref(), Some("completed" | "cancelled")))
    }
}

/// What the user is told about a failed reply: the server's reason when it
/// gave one, otherwise that Thingy could not answer.
pub(super) fn failure_words(failure: Option<&Failure>) -> &str {
    match failure {
        Some(Failure::Told(why)) if !why.trim().is_empty() => why,
        Some(Failure::Told(_)) | None => NO_ANSWER,
        Some(Failure::Lost(why)) => {
            log::warn!("a spoken reply failed: {why}");
            NO_ANSWER
        }
    }
}

/// The chat to show for `chat`, gone to from `before`: `chat`, unless it is
/// `fresh`, a chat made here whose run has not started, which the server
/// does not have and would answer "not found" for.
pub(super) fn known_chat(
    chat: Option<Uuid>,
    before: Option<Uuid>,
    fresh: Option<Uuid>,
) -> Option<Uuid> {
    let known = |chat: Option<Uuid>| chat.filter(|c| Some(*c) != fresh);
    known(chat).or_else(|| known(before))
}

/// The sentences of `text`, as the reader says them.
fn sentences(text: &str) -> Vec<String> {
    let mut reading = Reading::default();
    let mut lines = reading.push(text);
    lines.extend(reading.finish());
    lines
}

/// `text` as a message said aloud, with nothing to see.
fn said_message(text: String) -> Sent {
    Sent {
        message: text,
        images: Vec::new(),
        files: Vec::new(),
        voice: None,
        spoken: true,
        screen: None,
        thinking: None,
        model: None,
        bot_id: None,
    }
}

impl Voice {
    /// Sends what was said, and reads the reply out as it streams.
    pub(super) fn send(self: &Arc<Self>, id: u64, text: String, new_chat: bool) {
        let (chat, reply, dropped, stopping, pictures, typed) = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                return;
            };
            let stopping = s.stopping.take();
            let made = new_chat || s.chat.is_none();
            let chat = match s.chat {
                Some(chat) if !made => chat,
                _ => Uuid::new_v4(),
            };

            if made {
                s.fresh = Some(chat);
            }

            s.chat_before = s.chat;
            s.chat = Some(chat);
            s.title = None;
            s.reply += 1;
            s.run = None;
            s.run_done = false;
            s.reply_text.clear();
            s.resume = None;
            text.clone_into(&mut s.said);
            s.last_reply.clear();
            s.prev = None;
            s.line = None;
            s.step = None;
            s.rows.clear();
            s.progress = None;
            // A new message leaves the question unanswered on the server.
            let dropped = s
                .chat_before
                .map(|c| s.asks.drop_turns_of(&c.to_string()))
                .unwrap_or_default();
            let pictures = s.sharing.as_ref().map(Sharing::pictures);
            let typed = std::mem::take(&mut s.typed);
            (chat, s.reply, dropped, stopping, pictures, typed)
        };

        for query_id in dropped {
            self.emit(LiveEvent::Withdrawn { query_id });
        }

        let (teller, heard) = news::channel();
        let thingy = self.thingy.clone();
        let me = self.clone();
        // The run goes on in the chat whatever happens to the reader, so
        // it marks itself over here.
        self.runtime.spawn(async move {
            // What shows as the question is asked, not once the last answer let go.
            let frames = match &pictures {
                Some(pictures) => pictures.now().await,
                None => Vec::new(),
            };

            // Talked over: the turn it stopped lets go of the chat first.
            if let Some(stopping) = stopping {
                if let Err(e) = stopping.await {
                    log::debug!("stopping the last reply: {e}");
                }

                me.wait_free(chat).await;
            }

            // The chat shows the run when it is opened; nothing here draws it.
            let quiet = RunSink::new(|_| true).heard_by(Some(&teller as &dyn Listener));
            // Stopped, left or replaced by a newer question meanwhile: it is not sent.
            if !me.still_asked(id, reply) {
                return;
            }

            let answer = match pictures {
                Some(_) if frames.is_empty() => {
                    teller.tell(RunNews::Failed(Failure::Told(NOT_SEEN.into())));
                    return me.run_over(id, reply);
                }
                Some(_) => {
                    let ask = LiveAsk {
                        message: text,
                        source: LiveSource::Screen,
                        frames,
                        spoken: !typed,
                    };
                    thingy.post_live(chat, ask, quiet).await
                }
                // Said after a voice note, which shares nothing.
                None => thingy.post(chat, said_message(text), quiet).await,
            };

            if let Err(e) = &answer {
                log::warn!("sending a spoken message: {e}");
                teller.tell(RunNews::Failed(Failure::Lost(e.to_string())));
            }

            me.run_over(id, reply);
            // Dropping the teller ends the reader's stream.
        });
        self.follow_reply(id, heard, true);
    }

    /// Whether message `reply` of session `id` still waits to be sent.
    fn still_asked(&self, id: u64, reply: u64) -> bool {
        self.state()
            .live
            .as_ref()
            .is_some_and(|s| s.id == id && s.reply == reply && !s.run_done)
    }

    /// The run answering message `reply` of session `id` is over.
    fn run_over(&self, id: u64, reply: u64) {
        if let Some(s) = self
            .state()
            .live
            .as_mut()
            .filter(|s| s.id == id && s.reply == reply)
        {
            s.run = None;
            s.run_done = true;
        }
    }

    /// Reads the reply streaming into `heard` aloud, then tells live mode
    /// how it ended. `announce` says it answers a message just sent, which
    /// the chat shows once its run started.
    pub(super) fn follow_reply(self: &Arc<Self>, id: u64, heard: Heard, announce: bool) {
        let me = self.clone();
        let reader = async move {
            let said = me
                .state()
                .live
                .as_ref()
                .filter(|s| s.id == id)
                .map(|s| s.said.clone())
                .unwrap_or_default();
            let voiced = Voiced::new(0);
            let feed = Feed::Reply {
                heard,
                said,
                announce,
            };
            let outcome = me.read(id, feed, &voiced).await;
            me.reply_ended(id, outcome);
        };

        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            s.reader.start(&self.runtime, reader);
        }
    }

    /// The reply's stream ended: back to listening, waiting on an
    /// approval, or saying it failed.
    fn reply_ended(self: &Arc<Self>, id: u64, outcome: Outcome) {
        log::debug!("live {id}: the reply ended, {outcome:?}");
        let resume = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                return;
            };
            if !outcome.waits() {
                s.run = None;
                s.run_done = true;
            }
            if !outcome.started && !outcome.ok() {
                // Nothing reached the server: no chat to stay on.
                s.chat = s.chat_before;
                s.fresh = None;
            }
            if outcome.waits() {
                s.resume.take()
            } else {
                None
            }
        };
        let input = if outcome.ok() {
            if let Some(heard) = resume {
                // Answered already: the rest of the reply goes on.
                return self.follow_reply(id, heard, false);
            }

            if outcome.waits() {
                Input::Approval
            } else {
                Input::SpeakDone
            }
        } else if outcome.started {
            self.toast_failure(failure_words(outcome.failed.as_ref()));
            Input::ReplyFailed
        } else {
            self.toast_failure(match &outcome.failed {
                Some(Failure::Told(why)) => why,
                Some(Failure::Lost(_)) | None => NOT_SENT,
            });
            Input::NotSent
        };
        // An early turn ended while the key is still held: what it
        // means waits for the key.
        let held = self
            .state()
            .live
            .as_mut()
            .filter(|s| s.id == id && s.early.is_some() && s.live.phase() == Phase::Holding)
            .map(|s| s.early_end = Some(input.clone()))
            .is_some();
        if !held {
            self.ended_as(id, input);
        }
    }

    /// Hands live mode how the reply ended, and says an approval waits.
    pub(super) fn ended_as(self: &Arc<Self>, id: u64, input: Input) {
        let asked = matches!(input, Input::Approval);
        self.input(id, input);

        if asked {
            self.cue_reply(id);
        }
    }

    /// Reads the last reply again. False when there is nothing to read.
    pub(super) fn repeat(self: &Arc<Self>, id: u64) -> bool {
        let mut state = self.state();
        let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
            return true;
        };
        s.hush();
        let mut lines = sentences(&s.reply_text);

        if lines.is_empty() {
            lines = s.last_reply.clone();
        }

        if lines.is_empty() {
            return false;
        }

        let me = self.clone();
        s.reader.start(&self.runtime, async move {
            let voiced = Voiced::new(0);
            me.read(id, Feed::Lines(lines), &voiced).await;
            me.input(id, Input::SpeakDone);
        });
        true
    }

    /// The run answering session `id`'s message started. A message just
    /// sent, `said`, now shows in its chat.
    pub(super) fn started(&self, id: u64, run: String, said: Option<&str>) {
        let chat = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                return;
            };
            s.run = Some(run.clone());
            // The run started, so the server has the chat now.
            s.fresh = None;
            s.chat
        };

        let (Some(chat), Some(said)) = (chat, said) else {
            return;
        };
        self.thingy.add_live_chat(chat);
        self.thingy.set_session(Some(chat.to_string()));
        self.emit(LiveEvent::Sent {
            session: chat.to_string(),
            text: said.to_owned(),
            run,
        });
    }
}
