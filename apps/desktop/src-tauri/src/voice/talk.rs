//! Live mode on a realtime engine (`LiveTalk`): the engine hears the
//! microphone, decides when the user is done and answers in text, driving
//! the Mac itself. Live mode here only shows what it says and does; its
//! words never become a message.

use super::{Voice, session::UNAVAILABLE};
use serde_bytes::ByteBuf;
use std::sync::Arc;
use thingy_live::Input;
use thingy_proto::{LiveEngine, LiveTalkEvent};
use tokio::sync::mpsc;

const ENDED: &str = "Live mode ended. Start it again to go on.";
const NOT_SET_UP: &str =
    "This live engine is not set up on the server. Pick another in Settings, General.";

impl Voice {
    pub(super) async fn run_talk(
        self: Arc<Self>,
        id: u64,
        run: u64,
        engine: LiveEngine,
        mut sound: mpsc::Receiver<Vec<u8>>,
    ) {
        let chat = self
            .state()
            .live
            .as_ref()
            .filter(|s| s.id == id)
            .and_then(|s| s.known_chat());
        let (mut uplink, mut replies) = match self.thingy.live_talk(engine, chat).await {
            Ok(opened) => opened,
            Err(e) => return self.fail(id, UNAVAILABLE, format!("live talk did not open: {e}")),
        };
        let up = tauri::async_runtime::spawn(async move {
            while let Some(pcm) = sound.recv().await {
                if let Err(e) = uplink.send(&ByteBuf::from(pcm)).await {
                    log::debug!("live talk audio stopped going up: {e}");
                    return;
                }
            }

            if let Err(e) = uplink.finish() {
                log::debug!("ending live talk audio: {e}");
            }
        });
        // The reply so far, shown as Thingy's line.
        let mut reply = String::new();
        // A reply ended: the next words start a new one.
        let mut ended = false;

        loop {
            let event = match replies.next().await {
                Ok(Some(event)) => event,
                // The server ended it, such as at its length limit: say so
                // rather than listen into nothing.
                Ok(None) => {
                    up.abort();

                    if self.is_talk(id, run) {
                        self.fail(id, ENDED, "the live session ended".to_owned());
                    }

                    return;
                }
                Err(e) => {
                    up.abort();
                    return self.fail(id, UNAVAILABLE, format!("live talk broke: {e:#}"));
                }
            };

            if !self.is_talk(id, run) {
                break;
            }

            match event {
                LiveTalkEvent::Heard { text } => {
                    log::debug!("live talk {id}: heard {} chars", text.chars().count());
                    self.input(id, Input::Engaged);
                }
                LiveTalkEvent::Text { delta } => {
                    if std::mem::take(&mut ended) {
                        reply.clear();
                    }

                    reply.push_str(&delta);
                    self.show_line(id, &reply);
                }
                LiveTalkEvent::Step { description, .. } => {
                    self.set_step(id, Some(description), None);
                }
                LiveTalkEvent::StepDone { .. } => {}
                LiveTalkEvent::Interrupted {} => {
                    self.input(id, Input::Engaged);
                    reply.clear();
                    ended = false;
                }
                LiveTalkEvent::ReplyDone {} => ended = true,
                LiveTalkEvent::Unavailable {} => {
                    up.abort();
                    return self.fail(id, NOT_SET_UP, format!("{engine:?} is not set up"));
                }
                LiveTalkEvent::Failed { message } => {
                    up.abort();
                    return self.fail(id, &message, "the live engine stopped".to_owned());
                }
            }
        }

        up.abort();
    }

    /// Whether talk `run` of session `id` is the one running.
    fn is_talk(&self, id: u64, run: u64) -> bool {
        self.state()
            .live
            .as_ref()
            .is_some_and(|s| s.id == id && s.stt_run == run)
    }
}
