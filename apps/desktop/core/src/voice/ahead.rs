//! Clauses run before the turn ends (`Effect::Ahead`): each instant command
//! heard whole while the user still talks runs here at once, one after
//! another in the order said. One that does not run stops the rest, which
//! then go with the end of the turn in order. A correction drops those not
//! run yet. When the turn ends, what ran is left out of the message
//! (`thingy_live::rest`).

use super::{Voice, instant::run_instant};
use std::{sync::Arc, time::Instant};
use thingy_live::{Correction, Input, Rest, Toast, runs_ahead};
use thingy_proto::{ExpectTurn, desktop::Reply};
use tokio::sync::{mpsc, watch};

/// A clause sent ahead: its number in the turn, its words, and when it was
/// heard whole.
type Queued = (u64, String, Instant);

/// The clauses of one turn sent ahead of its end.
#[derive(Default)]
pub(super) struct Ahead {
    /// Runs them in order, once the first came.
    queue: Option<mpsc::UnboundedSender<Queued>>,
    /// How many were sent.
    sent: u64,
    /// The number of the last one done with, run or not.
    finished: Option<watch::Sender<u64>>,
    /// Those that ran, in order.
    done: Vec<String>,
    /// One did not run: the rest wait for the end of the turn.
    blocked: bool,
    /// The user took back what had not run yet.
    corrected: Option<Correction>,
}

impl Ahead {
    /// Whether any clause of this turn went ahead.
    pub(super) fn any(&self) -> bool {
        self.sent > 0
    }

    /// Whether clause `seq` may still run.
    fn runs(&self, seq: u64) -> bool {
        seq <= self.sent && !self.blocked && self.corrected.is_none()
    }
}

impl Voice {
    /// Runs `text`, a whole clause heard while the user still talks, after
    /// those sent before it.
    pub(super) fn run_ahead(self: &Arc<Self>, id: u64, text: String) {
        let mut state = self.state();
        let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
            return;
        };

        // A push-to-talk turn already started with all of the words: it
        // does this clause itself.
        if s.early.is_some() {
            return;
        }

        if s.ahead.queue.is_none() {
            let (queue, clauses) = mpsc::unbounded_channel();
            let (finished, _) = watch::channel(0);
            let task = self.runtime.spawn(self.clone().ahead_runner(id, clauses));
            s.tasks.push(task.abort_handle());
            s.ahead.queue = Some(queue);
            s.ahead.finished = Some(finished);
        }

        s.ahead.sent += 1;
        let seq = s.ahead.sent;
        log::info!("live {id}: clause {seq} runs ahead of the end of the turn");

        if let Some(queue) = &s.ahead.queue {
            let _ = queue.send((seq, text, Instant::now()));
        }
    }

    /// The user corrected themselves: clauses not run yet are dropped.
    pub(super) fn retract_ahead(&self, id: u64, correction: Correction) {
        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            log::info!("live {id}: correction heard ({correction:?}); dropping clauses not run");
            s.ahead.corrected = Some(correction);
        }
    }

    /// Runs the clauses of session `id` in the order they come.
    async fn ahead_runner(self: Arc<Self>, id: u64, mut clauses: mpsc::UnboundedReceiver<Queued>) {
        while let Some((seq, text, heard)) = clauses.recv().await {
            let runs = self
                .state()
                .live
                .as_ref()
                .filter(|s| s.id == id)
                .is_some_and(|s| s.ahead.runs(seq));
            let ran = match runs {
                true => self.run_clause(id, seq, &text, heard).await,
                false => false,
            };

            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                return;
            };

            match (runs, ran) {
                (_, true) => s.ahead.done.push(text),
                (true, false) => s.ahead.blocked = true,
                (false, _) => {}
            }

            if let Some(finished) = &s.ahead.finished {
                finished.send_replace(seq);
            }
        }
    }

    /// Runs one clause; whether it did.
    async fn run_clause(self: &Arc<Self>, id: u64, seq: u64, text: &str, heard: Instant) -> bool {
        let Some((action, request)) = self.instant_action(id, text) else {
            return false;
        };
        let started = Instant::now();
        let reply = run_instant(action.clone(), request).await;
        log::info!(
            "live {id}: clause {seq} {}: waited {} ms, ran in {} ms",
            match &reply {
                Reply::Done { .. } => "done",
                _ => "did not run",
            },
            started.duration_since(heard).as_millis(),
            started.elapsed().as_millis()
        );

        match reply {
            Reply::Done { .. } => {
                self.toast(&action.label());
                true
            }
            reply => {
                log::info!("live {id}: clause {seq} goes at the end of the turn: {reply:?}");
                false
            }
        }
    }

    /// The user paused and the words may be sent soon: the server picks
    /// the step they are on the screen now, so the turn acts at once when
    /// it comes with the same words. Instant commands and turns whose
    /// clauses already ran need no pick.
    pub(super) fn expect_turn(self: &Arc<Self>, id: u64) {
        if self.watching(id) || !self.thingy.mac_screen() {
            return;
        }

        let text = {
            let state = self.state();
            let Some(s) = state.live.as_ref().filter(|s| s.id == id && !s.ahead.any()) else {
                return;
            };
            s.live.text()
        };

        if text.trim().is_empty() || runs_ahead(&text) {
            return;
        }

        let thingy = self.thingy.clone();
        self.runtime.spawn(async move {
            // A server from before it does not answer it; the turn picks then.
            if let Err(e) = thingy.call(ExpectTurn { text }).await {
                log::debug!("asking the server to pick ahead: {e}");
            }
        });
    }

    /// The turn ended with `said`: once the clauses sent ahead are done
    /// with, what is left of it goes as the message, if anything. Returns
    /// false when no clause went ahead, so the turn goes as before.
    pub(super) fn finish_ahead(self: &Arc<Self>, id: u64, said: String, new_chat: bool) -> bool {
        let (sent, finished) = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                return false;
            };

            if !s.ahead.any() {
                s.ahead = Ahead::default();
                return false;
            }

            let finished = s.ahead.finished.as_ref().map(watch::Sender::subscribe);
            (s.ahead.sent, finished)
        };
        let me = self.clone();
        let task = self.runtime.spawn(async move {
            if let Some(mut finished) = finished {
                let _ = finished.wait_for(|at| *at >= sent).await;
            }

            let ahead = {
                let mut state = me.state();
                let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                    return;
                };
                std::mem::take(&mut s.ahead)
            };

            match thingy_live::rest(&said, &ahead.done, ahead.corrected) {
                Rest::Nothing => {
                    log::info!("live {id}: the whole turn ran ahead of its end");
                    me.input(id, Input::SpeakDone);
                }
                Rest::Stopped => {
                    me.toast(Toast::Stopped.as_ref());
                    me.input(id, Input::SpeakDone);
                }
                Rest::Send(text) => me.send_turn(id, text, new_chat),
            }
        });

        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            s.tasks.push(task.abort_handle());
        }

        true
    }
}
