//! The server's live transcription of the microphone (`Dictate`): opening
//! one, its words, the words that may still change, retrying when it
//! fails, and the last words of a released hold.

use super::{
    Voice,
    session::{HEARD_NOTHING, MIC_CHUNKS, UNAVAILABLE},
};
use crate::error::DesktopError;
use serde_bytes::ByteBuf;
use std::{sync::Arc, time::Duration};
use thingy_live::Input;
use thingy_live::Phase;
use thingy_proto::{ApiError, Dictation, LiveEngine};
use tokio::{sync::mpsc, time::sleep};

/// Failed transcriptions in a row before live mode gives up.
const STT_TRIES: u32 = 3;
/// Wait before opening a transcription again after one failed.
const STT_RETRY: Duration = Duration::from_secs(1);
/// Tries while the server has no transcription free, waiting longer each
/// time, about half a minute in all.
const BUSY_TRIES: u32 = 6;
/// The longest wait between those tries.
const BUSY_WAIT: Duration = Duration::from_secs(8);
/// How long letting go of Option waits for the last words.
const FINISH_WAIT: Duration = Duration::from_secs(2);
const BUSY: &str = "Voice is busy in another window or on another device. Try again in a moment.";

/// How a transcription ended.
enum SttEnd {
    /// It is no longer the one running, or live mode is leaving.
    Stale,
    /// The server said all it heard. `tail` is what the words so far left
    /// out, when the whole text starts with them.
    Done {
        tail: Option<String>,
    },
    /// The stream closed without its text.
    Closed,
    Failed {
        busy: bool,
        message: String,
    },
}

/// The whole words `new` starts with that `old` had too, through the space
/// after the last of them: words the transcription kept as it went on, which
/// show like settled ones. A word still being said is never steady, as no
/// space follows it yet.
fn steady<'a>(old: &str, new: &'a str) -> &'a str {
    let same = old
        .char_indices()
        .zip(new.chars())
        .find(|((_, a), b)| a != b)
        .map_or(old.len().min(new.len()), |((i, _), _)| i);
    // A last word `old` ended on that `new` follows with a space is done.
    let space = new[same..]
        .chars()
        .next()
        .filter(|c| same == old.len() && c.is_whitespace())
        .map_or(0, char::len_utf8);
    let shared = &new[..same + space];

    match shared.rfind(char::is_whitespace) {
        Some(space) if shared[..space].trim().is_empty() => "",
        Some(space) => &new[..=space],
        None => "",
    }
}

/// Whether a hold that heard `words` got nothing but silence from a
/// microphone that gave sound (`heard_any`) whose loudest sample was
/// `loudest`. A microphone that gave nothing yet, such as while macOS asks
/// for it, is not silent.
fn silent(words: &str, heard_any: bool, loudest: u16) -> bool {
    words.trim().is_empty() && heard_any && loudest == 0
}

/// Whether the server turned a transcription away for want of a slot.
fn busy(api: Option<&ApiError>) -> bool {
    matches!(api, Some(ApiError::Conflict { .. }))
}

impl Voice {
    pub(super) fn transcribe(self: &Arc<Self>, id: u64) {
        let (stt, sound) = mpsc::channel(MIC_CHUNKS);
        let run = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                return;
            };
            s.stt = Some(stt);
            s.stt_run += 1;
            s.finishing = None;
            s.clear_partial();
            s.loudest = 0;
            s.heard_any = false;
            s.stt_run
        };
        let me = self.clone();
        let engine = self.thingy.live_engine();

        // A realtime engine hears and answers itself; the default one only gives words.
        if !matches!(engine, LiveEngine::ElevenLabs | LiveEngine::Unknown) {
            self.runtime
                .spawn(async move { me.run_talk(id, run, engine, sound).await });
            return;
        }

        self.runtime
            .spawn(async move { me.run_transcription(id, run, sound).await });
    }

    /// Whether session `id` has a transcription running, not one ending
    /// for a hold let go.
    pub(super) fn transcribing(&self, id: u64) -> bool {
        self.state()
            .live
            .as_ref()
            .is_some_and(|s| s.id == id && s.stt.is_some() && s.finishing.is_none())
    }

    pub(super) fn end_transcription(&self, id: u64) {
        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            // Dropping the sender ends the audio; the run's last words no
            // longer count.
            s.stt = None;
            s.stt_run += 1;
            s.finishing = None;
            s.clear_partial();
        }
    }

    /// Whether transcription `run` of session `id` is the one running.
    fn is_run(&self, id: u64, run: u64) -> bool {
        self.state()
            .live
            .as_ref()
            .is_some_and(|s| s.id == id && s.stt_run == run)
    }

    async fn run_transcription(
        self: Arc<Self>,
        id: u64,
        run: u64,
        mut sound: mpsc::Receiver<Vec<u8>>,
    ) {
        // `Dictate` also sends the words that may still change, so they show
        // as they are said.
        let (mut uplink, mut replies) = match self.thingy.dictate().await {
            Ok(opened) => opened,
            Err(e) => {
                let api = match &e {
                    DesktopError::Api(api) => Some(api),
                    _ => None,
                };
                let end = SttEnd::Failed {
                    busy: busy(api),
                    message: e.to_string(),
                };
                return self.stt_ended(id, run, end);
            }
        };
        let up = self.runtime.spawn(async move {
            let mut sent = 0usize;

            while let Some(pcm) = sound.recv().await {
                sent += pcm.len();

                if let Err(e) = uplink.send(&ByteBuf::from(pcm)).await {
                    log::debug!("live audio stopped going up: {e}");
                    return;
                }
            }

            log::info!("live transcription {run}: {sent} bytes of audio sent");

            if let Err(e) = uplink.finish() {
                log::debug!("ending live audio: {e}");
            }
        });
        let mut heard = String::new();
        let end = loop {
            match replies.next().await {
                Ok(Some(Dictation::Words { text })) => {
                    if !self.is_run(id, run) {
                        break SttEnd::Stale;
                    }

                    if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
                        s.stt_failures = 0;
                        s.stt_busy = 0;
                        // Settled words take the place of the guess.
                        s.clear_partial();
                    }
                    heard.push_str(&text);
                    super::reply::warm_screen(self.thingy.mac_screen());
                    self.input(id, Input::Words(text));
                    self.check_early(id);
                }
                Ok(Some(Dictation::Partial { text })) => {
                    if !self.is_run(id, run) {
                        break SttEnd::Stale;
                    }

                    super::reply::warm_screen(self.thingy.mac_screen());

                    // They show while the user may be talking, greyed.
                    if self.set_partial(id, text) && self.hearing(id) {
                        self.show(id);
                    }

                    // Whole clauses in them may run before the turn ends.
                    if let Some(steady) = self.steady_words(id) {
                        self.input(id, Input::Steady(steady));
                    }
                }
                Ok(Some(Dictation::Done { text })) => {
                    let tail = text.strip_prefix(heard.as_str()).map(str::to_owned);
                    break SttEnd::Done { tail };
                }
                Ok(None) => break SttEnd::Closed,
                Ok(Some(Dictation::Unavailable {})) => {
                    self.fail(
                        id,
                        UNAVAILABLE,
                        "the server has no live transcription".into(),
                    );
                    break SttEnd::Stale;
                }
                Err(e) => {
                    break SttEnd::Failed {
                        busy: busy(e.downcast_ref::<ApiError>()),
                        message: format!("{e:#}"),
                    };
                }
            }
        };
        up.abort();
        self.stt_ended(id, run, end);
    }

    /// Transcription `run` ended: a released hold takes its last words and
    /// sends; otherwise live mode must not go deaf, so it opens another.
    fn stt_ended(self: &Arc<Self>, id: u64, run: u64, end: SttEnd) {
        let finishing = self
            .state()
            .live
            .as_ref()
            .is_some_and(|s| s.id == id && s.finishing == Some(run));
        if finishing {
            if let SttEnd::Done { tail: Some(tail) } = &end
                && !tail.trim().is_empty()
            {
                self.input(id, Input::Words(tail.clone()));
            }

            if let SttEnd::Failed { message, .. } = &end {
                log::warn!("live transcription, finishing: {message}");
            }

            return self.finish_hold(id, run);
        }

        let listening = self
            .state()
            .live
            .as_ref()
            .is_some_and(|s| s.id == id && s.stt_run == run && s.stt.is_some());
        if !listening {
            return;
        }

        match end {
            SttEnd::Stale => {}
            // The server ended it, such as at its length limit.
            SttEnd::Done { .. } => self.transcribe(id),
            SttEnd::Closed => self.stt_failed(id, run, false, "the transcription ended".into()),
            SttEnd::Failed { busy, message } => self.stt_failed(id, run, busy, message),
        }
    }

    /// Opens the transcription again, unless it keeps failing. While the
    /// server has none free it waits longer each time, saying nothing.
    fn stt_failed(self: &Arc<Self>, id: u64, run: u64, busy: bool, message: String) {
        log::warn!("live transcription: {message}");
        let tries = {
            let mut state = self.state();
            let Some(s) = state
                .live
                .as_mut()
                .filter(|s| s.id == id && s.stt_run == run && s.stt.is_some())
            else {
                return;
            };
            let tries = if busy {
                &mut s.stt_busy
            } else {
                &mut s.stt_failures
            };
            *tries += 1;
            *tries
        };
        let wait = if busy {
            if tries > BUSY_TRIES {
                return self.fail(id, BUSY, message);
            }

            STT_RETRY
                .saturating_mul(1u32 << (tries - 1).min(4))
                .min(BUSY_WAIT)
        } else {
            if tries >= STT_TRIES {
                return self.fail(id, UNAVAILABLE, message);
            }

            STT_RETRY
        };
        let me = self.clone();
        self.runtime.spawn(async move {
            sleep(wait).await;

            if me.is_run(id, run) {
                me.transcribe(id);
            }
        });
    }

    /// Option came up after a hold. The words said last may still be on
    /// their way, so the audio ends and the hold waits for the server's last
    /// words, up to `FINISH_WAIT`, before it sends.
    pub(super) fn release(self: &Arc<Self>) {
        let finishing = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut() else {
                return;
            };
            if s.live.phase() != Phase::Holding || s.finishing.is_some() {
                None
            } else if s.stt.take().is_some() {
                // Dropping the sender ends the audio going up.
                s.finishing = Some(s.stt_run);
                Some((s.id, s.stt_run))
            } else {
                None
            }
        };
        let Some((id, run)) = finishing else {
            return self.input_now(Input::HoldEnd);
        };
        self.show(id);
        let me = self.clone();
        self.runtime.spawn(async move {
            sleep(FINISH_WAIT).await;
            me.finish_hold(id, run);
        });
    }

    /// Whether session `id` listens or is in a hold of Option.
    fn hearing(&self, id: u64) -> bool {
        self.state()
            .live
            .as_ref()
            .is_some_and(|s| s.id == id && super::control::hearing(s.live.phase()))
    }

    /// The words that may still change are now `text`. False when they
    /// were already, so nothing needs drawing.
    fn set_partial(&self, id: u64, text: String) -> bool {
        let mut state = self.state();
        let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
            return false;
        };

        if s.partial == text {
            return false;
        }

        s.steady = steady(&s.partial, &text).to_owned();
        s.partial = text;
        true
    }

    /// The words after the settled ones that stayed the same so far.
    fn steady_words(&self, id: u64) -> Option<String> {
        let state = self.state();
        let s = state.live.as_ref().filter(|s| s.id == id)?;
        Some(s.steady.clone()).filter(|steady| !steady.trim().is_empty())
    }

    /// The hold waiting on transcription `run` ends now. A hold that heard
    /// no words from a microphone giving only silence says so and sends
    /// nothing.
    fn finish_hold(self: &Arc<Self>, id: u64, run: u64) {
        let finishing = self
            .state()
            .live
            .as_mut()
            .filter(|s| s.id == id && s.finishing == Some(run))
            .map(|s| {
                s.finishing = None;
                s.clear_partial();
                silent(&s.live.text(), s.heard_any, s.loudest)
            });

        match finishing {
            Some(true) => self.fail(id, HEARD_NOTHING, "the microphone gave only silence".into()),
            Some(false) => self.input(id, Input::HoldEnd),
            None => {}
        }
    }
}

#[cfg(test)]
#[path = "../tests/voice/transcribe.rs"]
mod tests;
