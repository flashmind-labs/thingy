//! Instant commands in live mode: "scroll down", "next tab", "open Safari",
//! "tile left", "pause the video", "undo all of that" and the like run here
//! on the Mac at once, with no model and no server (`thingy_live::Instants`
//! decides). One that fails goes to the assistant as an ordinary message.

use super::Voice;
use crate::desktop::{self, journal::journal};
use std::{sync::Arc, time::Instant};
use thingy_live::{Action, Input};
use thingy_proto::desktop::{Reply, Request};
use tokio::sync::mpsc;

impl Voice {
    /// Runs `text` as an instant command when it is one, sending it as a
    /// message if it fails. Returns whether it took it.
    pub(super) fn instant(self: &Arc<Self>, id: u64, text: &str, new_chat: bool) -> bool {
        let Some((action, request)) = self.instant_action(id, text) else {
            return false;
        };

        log::info!("live {id}: instant command: {}", action.label());
        let me = self.clone();
        let text = text.to_owned();
        self.runtime.spawn(async move {
            let started = Instant::now();
            let reply = run_instant(action.clone(), request).await;
            log::info!(
                "live {id}: instant command ran in {} ms",
                started.elapsed().as_millis()
            );

            match reply {
                Reply::Done { .. } => {
                    me.toast(&action.label());
                    me.input(id, Input::SpeakDone);
                }
                // "Undo all of that" with nothing to undo: the assistant could
                // only guess. A video off YouTube still goes to it, which can
                // find the player's own button.
                Reply::Failed { reason, .. } if action == Action::Rewind => {
                    log::info!("live {id}: instant command did not run: {reason}");
                    me.toast(&reason);
                    me.input(id, Input::SpeakDone);
                }
                reply => {
                    log::info!("live {id}: instant command did not run, sending it: {reply:?}");
                    me.send(id, text, new_chat);
                }
            }
        });
        true
    }

    /// The instant command `text` is, with the request that does it, when
    /// this Mac may run it now. Takes it from the session's commands, so
    /// "again" repeats it.
    pub(super) fn instant_action(
        self: &Arc<Self>,
        id: u64,
        text: &str,
    ) -> Option<(Action, Option<Request>)> {
        // Live mode that watches acts on nothing, nor does "Let Thingy use
        // this Mac" off.
        if self.watching(id) || !self.thingy.mac_screen() {
            return None;
        }

        let action = {
            let mut state = self.state();
            let s = state.live.as_mut().filter(|s| s.id == id)?;
            s.instants.take(text, Instant::now())?
        };
        // A click needs the pointer; with none, the assistant takes it.
        let request = action.request(desktop::pointer());

        if request.is_none() && matches!(action, Action::Click { .. }) {
            return None;
        }

        Some((action, request))
    }

    /// Types `text` for live session `id`'s dictation, after what it typed
    /// before; `done` ends it. The words are one task for "undo all of
    /// that".
    pub(super) fn dictate(self: &Arc<Self>, id: u64, text: String, done: bool) {
        let mut state = self.state();
        let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
            return;
        };

        if s.dictating.is_none() {
            let (words, mut typing) = mpsc::unbounded_channel::<String>();
            let task = self.runtime.spawn(async move {
                journal().begin(desktop::hands::front_pid());

                while let Some(text) = typing.recv().await {
                    let typed = tokio::task::spawn_blocking(move || {
                        desktop::run_here(Request::Type { text })
                    })
                    .await;

                    if let Ok(Reply::Failed { reason, .. }) = typed {
                        log::info!("live {id}: dictation did not type: {reason}");
                    }
                }

                journal().end();
            });
            s.tasks.push(task.abort_handle());
            s.dictating = Some(words);
        }

        if !text.is_empty()
            && let Some(words) = &s.dictating
        {
            let _ = words.send(text);
        }

        // The sender goes: the typing ends once the words are in.
        if done {
            s.dictating = None;
        }
    }
}

/// Runs an instant command off the async workers: its request when it has
/// one, else the desktop's own way of doing it.
pub(super) async fn run_instant(action: Action, request: Option<Request>) -> Reply {
    tokio::task::spawn_blocking(move || match request {
        Some(request) => desktop::run_here(request),
        None => desktop::instant::run(&action),
    })
    .await
    .unwrap_or_else(|e| Reply::Failed {
        reason: format!("the command stopped: {e}"),
        missing: None,
    })
}
