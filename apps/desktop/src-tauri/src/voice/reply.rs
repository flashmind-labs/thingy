//! Sending what was said and following the reply: how its stream ended,
//! and repeating it.

use super::{
    Voice,
    event::LiveEvent,
    news::{self, Heard},
    reader::{Feed, Voiced},
};
use crate::thingy::{Failure, LiveUse, RunNews, Sent};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};
use tauri::ipc::Channel;
use thingy_live::{Input, Phase, Reading};
use thingy_proto::desktop::Tree;
use uuid::Uuid;

/// Elements the screen sent with a spoken message lists.
const SCREEN_ELEMENTS: u32 = 150;
/// How long reading it may hold the message back.
const SCREEN_WAIT: Duration = Duration::from_millis(1500);
/// How often the screen is read ahead while the user talks.
const WARM_EVERY: Duration = Duration::from_secs(2);
/// When the screen was last read ahead.
static WARMED: Mutex<Option<Instant>> = Mutex::new(None);

const NOT_SENT: &str = "Could not send";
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

/// How long after live mode was last used starting it again goes on in
/// the same chat.
pub(super) const RESUME_WITHIN: Duration = Duration::from_secs(30 * 60);

/// The chat live mode starts in: `viewed`, the one on screen, else the one
/// live mode talked in last when that was within `RESUME_WITHIN`, else a
/// new one.
pub(super) fn start_chat(
    viewed: Option<Uuid>,
    last: Option<LiveUse>,
    now: SystemTime,
) -> Option<Uuid> {
    let recent = |last: &LiveUse| {
        now.duration_since(last.at)
            .is_ok_and(|ago| ago <= RESUME_WITHIN)
    };
    viewed.or_else(|| last.filter(recent).map(|last| last.chat))
}

/// The sentences of `text`, as the reader says them.
fn sentences(text: &str) -> Vec<String> {
    let mut reading = Reading::default();
    let mut lines = reading.push(text);
    lines.extend(reading.finish());
    lines
}

impl Voice {
    /// Sends what was said, and reads the reply out as it streams.
    pub(super) fn send(self: &Arc<Self>, id: u64, text: String, new_chat: bool) {
        let (chat, reply, dropped, stopping) = {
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
            // A new message leaves the question unanswered on the server.
            let dropped = s
                .chat_before
                .map(|c| s.asks.drop_turns_of(&c.to_string()))
                .unwrap_or_default();
            (chat, s.reply, dropped, stopping)
        };

        for query_id in dropped {
            self.emit(LiveEvent::Withdrawn { query_id });
        }

        let (teller, heard) = news::channel();
        let thingy = self.thingy.clone();
        let me = self.clone();
        // The run goes on in the chat whatever happens to the reader, so
        // it marks itself over here.
        tauri::async_runtime::spawn(async move {
            let screen = screen_now(thingy.use_mac()).await;
            let sent = Sent {
                message: text,
                images: Vec::new(),
                files: Vec::new(),
                voice: None,
                spoken: true,
                screen,
            };
            // The chat shows the run when it is opened; nothing here draws it.
            let quiet = Channel::new(|_| Ok(()));

            // Talked over: the turn it stopped lets go of the chat first.
            if let Some(stopping) = stopping {
                if let Err(e) = stopping.await {
                    log::debug!("stopping the last reply: {e}");
                }

                me.wait_free(chat).await;
            }

            let answer = thingy.post_heard(chat, sent, quiet, Some(&teller)).await;
            if let Err(e) = &answer {
                log::warn!("sending a spoken message: {e}");
                teller.tell(RunNews::Failed(Failure::Lost(e.to_string())));
            }

            me.run_over(id, reply);
            // Dropping the teller ends the reader's stream.
        });
        self.follow_reply(id, heard, true);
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
            s.reader.start(reader);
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
            self.toast_failure(NOT_SENT);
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
        s.reader.start(async move {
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

#[cfg(test)]
#[path = "../tests/voice_reply.rs"]
mod tests;

/// What the Mac shows, for a spoken message to carry when "Let Thingy use
/// this Mac" is on (`use_mac`): live mode then acts on it at once.
async fn screen_now(use_mac: bool) -> Option<Tree> {
    if !use_mac {
        return None;
    }

    let read = tauri::async_runtime::spawn_blocking(|| crate::desktop::screen(SCREEN_ELEMENTS));

    match tokio::time::timeout(SCREEN_WAIT, read).await {
        Ok(Ok(screen)) => screen,
        Ok(Err(e)) => {
            log::warn!("reading the screen for live mode: {e}");
            None
        }
        Err(_) => {
            log::info!("the screen took too long to read; sending without it");
            None
        }
    }
}

/// Reads the screen ahead while the user talks, at most every
/// `WARM_EVERY`, so the message finds it read when it is sent.
pub(super) fn warm_screen(use_mac: bool) {
    if !use_mac {
        return;
    }

    {
        let mut warmed = WARMED.lock().unwrap_or_else(PoisonError::into_inner);

        if warmed.is_some_and(|at| at.elapsed() < WARM_EVERY) {
            return;
        }

        *warmed = Some(Instant::now());
    }

    tauri::async_runtime::spawn_blocking(|| {
        let _ = crate::desktop::screen(SCREEN_ELEMENTS);
    });
}
