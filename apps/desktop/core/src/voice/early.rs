//! Push to talk that starts early: while Option is held in the bar, each
//! stretch of settled words is checked on the server (`CheckUtterance`).
//! When they are likely meant for Thingy and already a whole request, the
//! turn starts then, so Thingy acts while the user is still talking. On
//! letting go, the same words let it go on; more or other words stop it and
//! send the full request as a correction. When the check is unsure or
//! fails, the turn waits for the key as before.

use super::Voice;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use thingy_live::{Input, Phase};
use thingy_proto::{CancelRun, CheckUtterance, UtteranceCheck};
use tokio::time::sleep;
use uuid::Uuid;

/// How likely the words must be meant for Thingy, and a whole request, for
/// the turn to start before the key is let go.
pub const EARLY_SURE: f64 = 0.75;
/// Fewest words worth checking.
pub const EARLY_WORDS: usize = 2;
/// How long a correction waits for the stopped early turn to let go of
/// the chat, checking every `FREE_EVERY`.
const FREE_WAIT: Duration = Duration::from_secs(3);
const FREE_EVERY: Duration = Duration::from_millis(150);

/// Whether a check says the turn can start now.
pub fn starts_early(check: &UtteranceCheck) -> bool {
    check.addressed >= EARLY_SURE && check.complete >= EARLY_SURE
}

/// What letting go does to a turn started early from `early`, now that
/// the whole of what was said is `full`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finish {
    /// The same request: the turn goes on.
    Same,
    /// More or other words: the turn stops, and this goes instead.
    Correction(String),
}

impl Finish {
    pub fn of(early: &str, full: &str) -> Self {
        let words = |text: &str| -> Vec<String> {
            text.split(|c: char| !c.is_alphanumeric() && c != '\'')
                .filter(|w| !w.is_empty())
                .map(str::to_lowercase)
                .collect()
        };

        if words(early) == words(full) {
            Self::Same
        } else {
            Self::Correction(format!(
                "The user finished speaking; full request: {}",
                full.trim()
            ))
        }
    }
}

impl Voice {
    /// New words while Option is held: checks them, once at a time,
    /// and starts the turn when they are a whole request meant for Thingy.
    pub(super) fn check_early(self: &Arc<Self>, id: u64) {
        let text = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| {
                s.id == id
                    && s.live.hold_only()
                    && s.live.phase() == Phase::Holding
                    && s.early.is_none()
                    && !s.checking
                    // Clauses already ran: the rest waits for the key.
                    && !s.ahead.any()
            }) else {
                return;
            };
            let text = s.live.text();

            if text.split_whitespace().count() < EARLY_WORDS {
                return;
            }

            s.checking = true;
            text
        };
        let me = self.clone();
        let task = self.runtime.spawn(async move {
            let check = me.thingy.call(CheckUtterance { text: text.clone() }).await;
            let start = match &check {
                Ok(check) => starts_early(check),
                Err(e) => {
                    log::debug!("checking the words so far: {e}");
                    false
                }
            };
            let (go, unsure) = {
                let mut state = me.state();
                let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                    return;
                };
                // A server that cannot tell (no Jev, or an older one) is not
                // asked again in this session.
                let unsure = match &check {
                    Ok(check) => check.addressed == 0.0 && check.complete == 0.0,
                    Err(_) => true,
                };
                s.checking = unsure;
                let go = start
                    && s.live.phase() == Phase::Holding
                    && s.early.is_none()
                    && s.live.text() == text;

                if go {
                    s.early = Some(text.clone());
                }

                (go, unsure)
            };

            if go {
                log::info!("live {id}: starting the turn before the key is let go");
                me.send(id, text, false);
            } else if !unsure {
                // Words that came during the check get theirs.
                me.check_early(id);
            }
        });

        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            s.tasks.push(task.abort_handle());
        }
    }

    /// What live mode sends, once the clauses that ran ahead of the end of
    /// the turn are left out.
    pub(super) fn send_or_finish(self: &Arc<Self>, id: u64, text: String, new_chat: bool) {
        if let Some(s) = self.state().live.as_ref().filter(|s| s.id == id) {
            log::info!(
                "live {id}: the turn ends {} ms after the last sound",
                s.live.last_sound().elapsed().as_millis()
            );
        }

        if self.finish_ahead(id, text.clone(), new_chat) {
            return;
        }

        self.send_turn(id, text, new_chat);
    }

    /// Sends the turn: a turn that started early goes on when the words
    /// are the same, and is corrected when they are not.
    pub(super) fn send_turn(self: &Arc<Self>, id: u64, text: String, new_chat: bool) {
        let early = {
            let mut state = self.state();
            state
                .live
                .as_mut()
                .filter(|s| s.id == id)
                .and_then(|s| s.early.take().map(|early| (early, s.early_end.take())))
        };
        let Some((early, ended)) = early else {
            if self.instant(id, &text, new_chat) {
                return;
            }

            return self.send(id, text, new_chat);
        };

        match Finish::of(&early, &text) {
            Finish::Same => {
                // The reply may have started aloud while the key was held,
                // which live mode, holding then, did not hear.
                let spoken = self.state().live.as_ref().is_some_and(|s| {
                    s.id == id && (s.playing.is_some() || !s.last_reply.is_empty())
                });
                if spoken {
                    self.input(id, Input::ReplyReady);
                }

                if let Some(ended) = ended {
                    self.ended_as(id, ended);
                }
            }
            Finish::Correction(correction) => self.correct(id, correction),
        }
    }

    /// The hold ended without sending, such as on another key: a turn
    /// started early from it stops too.
    pub(super) fn drop_early(self: &Arc<Self>, id: u64) {
        let stopping = {
            let mut state = self.state();
            let Some(s) = state
                .live
                .as_mut()
                .filter(|s| s.id == id && s.early.is_some())
            else {
                return;
            };
            s.early = None;
            s.early_end = None;
            s.hush();
            s.reader.stop();
            let run = if s.run_done { None } else { s.run.take() };
            s.run_done = true;
            run
        };

        if let Some(run) = stopping {
            let thingy = self.thingy.clone();
            self.runtime.spawn(async move {
                if let Err(e) = thingy.call(CancelRun { id: run }).await {
                    log::warn!("stopping an early turn: {e}");
                }
            });
        }
    }

    /// Waits a little for a stopped turn to let go of `chat`.
    pub(super) async fn wait_free(&self, chat: Uuid) {
        let started = Instant::now();

        while started.elapsed() < FREE_WAIT {
            match self.thingy.active_run(&chat.to_string()).await {
                Ok(Some(_)) => sleep(FREE_EVERY).await,
                _ => break,
            }
        }
    }

    /// Stops the early turn and sends `correction` in the same chat once
    /// the chat is free.
    fn correct(self: &Arc<Self>, id: u64, correction: String) {
        let stopping = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                return;
            };
            s.hush();
            s.reader.stop();
            let run = if s.run_done { None } else { s.run.take() };
            s.run_done = true;
            (s.chat, run)
        };
        let me = self.clone();
        let task = self.runtime.spawn(async move {
            let (chat, run) = stopping;

            if let Some(run) = run
                && let Err(e) = me.thingy.call(CancelRun { id: run }).await
            {
                log::warn!("stopping an early turn: {e}");
            }

            if let Some(chat) = chat {
                me.wait_free(chat).await;
            }

            me.send(id, correction, false);
        });

        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            s.tasks.push(task.abort_handle());
        }
    }
}

#[cfg(test)]
#[path = "../tests/voice/early.rs"]
mod tests;
