//! Instant commands in live mode: "scroll down", "next tab", "open Safari"
//! and the like run here on the Mac at once, with no model and no server
//! (`thingy_live::Instants` decides). One that fails goes to the assistant
//! as an ordinary message.

use super::Voice;
use crate::desktop;
use std::{sync::Arc, time::Instant};
use thingy_live::Input;
use thingy_proto::desktop::Reply;

impl Voice {
    /// Runs `text` as an instant command when it is one, sending it as a
    /// message if it fails. Returns whether it took it.
    pub(super) fn instant(self: &Arc<Self>, id: u64, text: &str, new_chat: bool) -> bool {
        // "Let Thingy use this Mac" off: nothing acts on it.
        if !self.thingy.use_mac() {
            return false;
        }

        let action = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                return false;
            };
            s.instants.take(text, Instant::now())
        };
        let Some(action) = action else {
            return false;
        };
        let Some(request) = action.request(desktop::pointer()) else {
            return false;
        };

        log::info!("live {id}: instant command: {}", action.label());
        let me = self.clone();
        let text = text.to_owned();
        tauri::async_runtime::spawn(async move {
            let reply = tauri::async_runtime::spawn_blocking(move || desktop::run_here(request))
                .await
                .unwrap_or_else(|e| Reply::Failed {
                    reason: format!("the command stopped: {e}"),
                    missing: None,
                });

            match reply {
                Reply::Done { .. } => {
                    me.toast(&action.label());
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
}
