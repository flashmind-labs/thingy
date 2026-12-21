//! Voice notes: whether a notice is read aloud, and reading one out in
//! live mode, which only plays and never listens.

use super::{
    Voice,
    presence::Presence,
    reader::{Ready, Voiced},
    session::Start,
};
use crate::state::NoticeVoice;
use std::sync::Arc;
use thingy_live::Input;
use thingy_proto::{Notice, SpeakNotice, VoiceNote};
use tokio::sync::{mpsc, watch};

impl Voice {
    /// What `notice` does: offered on the orb's card or spoken when the
    /// Voice notes choice says so, the bar is closed, live mode is off, and
    /// the user is here and not on a call. Otherwise it is only a banner.
    pub fn wants(&self, notice: &Notice) -> NoticeVoice {
        let choice = self.thingy.notice_voice();
        let fits = choice != NoticeVoice::Off
            && notice.approval.is_none()
            && !notice.waiting
            && notice.app.is_none()
            && !(notice.title.trim().is_empty() && notice.body.trim().is_empty())
            && !self.shell.bar_open()
            && !self.is_live()
            && Presence::now().can_speak();
        if fits { choice } else { NoticeVoice::Off }
    }

    /// Reads `notice` out in live mode, or shows its banner when that fails.
    pub async fn speak_notice(self: Arc<Self>, notice: Notice) {
        let note = self
            .thingy
            .call(SpeakNotice {
                title: notice.title.clone(),
                body: notice.body.clone(),
            })
            .await;
        let note = match note {
            Ok(note) => note,
            Err(e) => {
                log::warn!("speaking a notice: {e}");
                self.shell.notify(&notice);
                return;
            }
        };

        if self.is_live() || self.shell.bar_open() {
            self.shell.notify(&notice);
            return;
        }

        let title = notice.title.clone();
        let notice = Box::new(notice);
        self.start(
            Start::Note {
                note,
                title,
                notice,
            },
            // Only played, so it stays out of the open chat.
            None,
        );
    }

    /// Plays the voice note that started live mode.
    pub(super) fn read_note(self: &Arc<Self>, id: u64, note: VoiceNote) {
        let me = self.clone();
        let reader = async move {
            let ready = Ready {
                text: note.text,
                audio: note.audio.data,
                filler: false,
                steers: 0,
            };
            let (tx, rx) = mpsc::channel(1);
            // The channel has room for it.
            let _ = tx.try_send(ready);
            drop(tx);
            let voiced = Voiced::new(1);
            let (_, ticks) = watch::channel(0);
            me.play(id, rx, ticks, &voiced, false).await;
            // Read: it ends here rather than listening for an answer.
            me.input(id, Input::Escape);
        };

        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            s.reader.start(&self.runtime, reader);
        }
    }
}
