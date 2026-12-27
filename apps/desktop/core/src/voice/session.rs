//! One live session from start to leaving: its state, the audio engine it
//! opens, and what the user is told when it ends.

use super::{
    Voice,
    ahead::Ahead,
    asks::Asks,
    audio::{Audio, MicChunk, MicDenied, Mics, Played},
    card,
    event::LiveEvent,
    hotkey,
    news::Heard,
    reader::Reader,
    rows::{Progress, Row},
};
use crate::desktop::{
    escape,
    sharing::{ShareError, Sharing},
};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Instant,
};
use thingy_live::{Input, Instants, Leaving, Live};
use thingy_proto::{Notice, VoiceNote};
use tokio::{
    runtime::Handle,
    sync::{mpsc, oneshot, watch},
    task::{AbortHandle, JoinHandle},
};
use uuid::Uuid;

/// Microphone stretches waiting to go up, about six seconds' worth: enough
/// to cover opening the transcription.
pub(super) const MIC_CHUNKS: usize = 64;
pub(super) const UNAVAILABLE: &str = "Voice is not available right now. Try again in a moment.";
const MIC_DENIED: &str =
    "Thingy cannot hear you. Allow it in System Settings, Privacy & Security, Microphone.";
/// Live mode's owner of an Escape monitor, apart from the overlay's.
const LIVE_ESCAPE: &str = "live";
const QUIET: &str = "Live mode ended after 30 minutes quiet.";
/// A hold whose microphone gave only silence: macOS hands that out when
/// Thingy's microphone permission is missing or no longer matches the app.
pub(super) const HEARD_NOTHING: &str = "Thingy heard nothing. Check the microphone in System Settings, Privacy & Security, Microphone.";

/// How live mode starts.
pub(super) enum Start {
    /// From a double click on the avatar: listens until it ends.
    Live,
    Note {
        note: VoiceNote,
        title: String,
        notice: Box<Notice>,
    },
}

/// Why the audio engine did not open.
enum OpenFailure {
    Denied(String),
    Other(String),
}

/// An audio engine on its way: the microphone's sound, the engine once it
/// runs, and why it did not.
pub(super) struct Opening {
    heard: mpsc::Receiver<MicChunk>,
    audio: watch::Receiver<Option<Arc<Audio>>>,
    failed: oneshot::Receiver<OpenFailure>,
}

/// Opens the engine off the async workers. Without `listen` it only plays,
/// which needs no microphone permission. `mics` says which microphones go
/// without voice processing. Dropping the `Opening` closes it.
pub(super) fn open_audio(runtime: &Handle, listen: bool, mics: Mics) -> Opening {
    let (mic, heard) = mpsc::channel(MIC_CHUNKS);
    let (opened, audio) = watch::channel(None);
    let (fail, failed) = oneshot::channel();
    runtime.spawn(async move {
        let mic = listen.then_some(mic);
        let open = tokio::task::spawn_blocking(move || Audio::open(mic, mics)).await;
        let failure = match open {
            Ok(Ok(audio)) => {
                // Nobody waiting means live mode already ended, and the
                // engine closes as it drops here.
                let _ = opened.send(Some(Arc::new(audio)));
                return;
            }
            Ok(Err(e)) if e.is::<MicDenied>() => OpenFailure::Denied(format!("{e:#}")),
            Ok(Err(e)) => OpenFailure::Other(format!("{e:#}")),
            Err(e) => OpenFailure::Other(format!("the audio did not start: {e}")),
        };
        // Nobody waiting means nobody needs to hear it.
        let _ = fail.send(failure);
    });
    Opening {
        heard,
        audio,
        failed,
    }
}

/// Audio playing now, for the orb.
pub(super) struct Playing {
    pub(super) since: Instant,
    pub(super) played: Played,
}

/// One live session, from start to leaving.
pub(super) struct Session {
    pub(super) id: u64,
    pub(super) live: Live,
    pub(super) chat: Option<Uuid>,
    /// `chat` when it was made here for a message whose run has not started
    /// yet, so the server does not have it. Never shown or made current.
    pub(super) fresh: Option<Uuid>,
    /// The chat before the last message, gone back to when it was not sent.
    pub(super) chat_before: Option<Uuid>,
    pub(super) title: Option<String>,
    /// A voice note read out: no transcription, and it ends when read.
    pub(super) note: bool,
    /// The notice a voice note reads, shown as a banner when it cannot be.
    pub(super) notice: Option<Box<Notice>>,
    /// The engine once it opened.
    pub(super) audio: watch::Receiver<Option<Arc<Audio>>>,
    /// Microphone sound for the transcription that runs.
    pub(super) stt: Option<mpsc::Sender<Vec<u8>>>,
    /// Counts transcriptions, so words from an ended one are dropped.
    pub(super) stt_run: u64,
    pub(super) stt_failures: u32,
    /// Tries while the server had no transcription free.
    pub(super) stt_busy: u32,
    /// The transcription whose last words a released hold waits for.
    pub(super) finishing: Option<u64>,
    /// Words after the settled ones that may still change, shown muted
    /// while Option is held.
    pub(super) partial: String,
    /// The start of `partial` that stayed the same as it grew.
    pub(super) steady: String,
    /// The loudest sample the microphone gave since the transcription
    /// opened, to tell a silent microphone from someone saying nothing.
    pub(super) loudest: u16,
    /// Whether the microphone gave any sound since then, silent or not.
    pub(super) heard_any: bool,
    /// When live mode started, to log how long the microphone took.
    pub(super) started: Instant,
    /// The microphone sent its first sound: live mode hears from now on.
    pub(super) mic_ready: bool,
    pub(super) failure: Option<String>,
    /// Counts messages sent, so a reply that ended late changes nothing.
    pub(super) reply: u64,
    /// The run answering the last message, once it started.
    pub(super) run: Option<String>,
    /// That run is over: there is nothing left to cancel.
    pub(super) run_done: bool,
    /// Cancelling a run the user talked over or stopped, which the next
    /// message waits for.
    pub(super) stopping: Option<JoinHandle<()>>,
    /// The Mac's count of stops that live mode made itself, cancelling a
    /// turn: the stop follower leaves those alone.
    pub(super) own_stop: u64,
    /// Counts the times words were sent into the turn: a line queued to be
    /// read before the latest is dropped, as it answered what came before.
    pub(super) steers: u64,
    /// The reply's text so far, for "repeat that".
    pub(super) reply_text: String,
    /// An answer given while the reply was still read out, to follow once
    /// what came before the approval is said.
    pub(super) resume: Option<Heard>,
    /// Reading a reply or a note aloud.
    pub(super) reader: Reader,
    pub(super) playing: Option<Playing>,
    pub(super) mic_level: f32,
    /// What the user sent last, so fillers are in its language.
    pub(super) said: String,
    /// The sentences said aloud last, for "repeat that" when the reply's
    /// text is not known.
    pub(super) last_reply: Vec<String>,
    pub(super) line: Option<String>,
    pub(super) prev: Option<String>,
    pub(super) step: Option<String>,
    /// The connected app the step uses, for its logo.
    pub(super) step_app: Option<String>,
    /// What the reply's tool steps found, for the card under it.
    pub(super) rows: Vec<Row>,
    /// How far the reply's task checklist got.
    pub(super) progress: Option<Progress>,
    /// The approvals waiting, for an orb opened after they came and for
    /// their notifications if live mode ends first.
    pub(super) asks: Asks,
    /// The sheet of what to say is open.
    pub(super) sheet: bool,
    /// A push-to-talk turn started before the key was let go, from these
    /// words.
    pub(super) early: Option<String>,
    /// A check of the words so far is on its way.
    pub(super) checking: bool,
    /// How that early turn's reply ended while the key was still held, for
    /// once it is let go.
    pub(super) early_end: Option<Input>,
    pub(super) tasks: Vec<AbortHandle>,
    /// Instant commands said in this session, for "again".
    pub(super) instants: Instants,
    /// Types a dictation's words in order, while one goes on.
    pub(super) dictating: Option<mpsc::UnboundedSender<String>>,
    /// The clauses of this turn run before it ended.
    pub(super) ahead: Ahead,
    /// The screen the user shares, which questions carry pictures of; `None`
    /// for a voice note.
    pub(super) sharing: Option<Sharing>,
    /// The microphone is on.
    pub(super) hears: bool,
    /// The microphone could not be opened.
    pub(super) no_mic: bool,
    /// Why live mode does not hear, shown until the microphone is on again.
    pub(super) problem: Option<String>,
    /// The message about to go was typed.
    pub(super) typed: bool,
}

impl Session {
    /// The chat to show and make current: `chat`, unless the server does
    /// not have it yet, then the one before it.
    pub(super) fn known_chat(&self) -> Option<Uuid> {
        super::reply::known_chat(self.chat, self.chat_before, self.fresh)
    }

    /// Drops the words that may still change.
    pub(super) fn clear_partial(&mut self) {
        self.partial.clear();
        self.steady.clear();
    }

    /// Stops anything being read out.
    pub(super) fn hush(&mut self) {
        self.reader.stop();

        if let Some(audio) = self.audio.borrow().as_ref() {
            audio.stop_playing();
        }

        self.playing = None;
        self.step = None;
    }
}

#[derive(Default)]
pub(super) struct State {
    pub(super) taps: hotkey::Taps,
    pub(super) hold: hotkey::Hold,
    pub(super) live: Option<Session>,
    /// The microphone opened when Option went down in the open bar, for
    /// the press it went down for, so a hold hears its first word.
    pub(super) warm: Option<(u64, Opening)>,
    /// The new notice the orb's card offers to read aloud.
    pub(super) card: Option<card::Pending>,
    /// What the last two taps of Option did, for a third that follows.
    pub(super) two: Option<hotkey::Two>,
    /// The hold of Option under way records a voice note in the bar.
    pub(super) recording: bool,
}

impl Voice {
    pub(super) fn start(self: &Arc<Self>, how: Start, chat: Option<Uuid>) {
        let sharing = match how {
            Start::Live => match Sharing::start() {
                Ok(sharing) => Some(sharing),
                Err(why) => return self.cannot_watch(why),
            },
            Start::Note { .. } => None,
        };
        let now = Instant::now();
        let mode = self.end_mode();
        let id = self.lives.fetch_add(1, Ordering::Relaxed) + 1;
        let ((mut live, effects), note) = match how {
            Start::Live => (Live::listening(mode, now), None),
            Start::Note {
                note,
                title,
                notice,
            } => (Live::speaking(mode, now), Some((note, title, notice))),
        };
        live.set_pause(self.thingy.pause_length().into());
        // Live mode only watches: what is said never types, clicks or steers.
        live.set_steers(false);
        let card = {
            let mut state = self.state();

            if state.live.is_some() {
                return;
            }

            let card = state.card.take();
            let warm = state.warm.take().map(|(_, opening)| opening);
            // A voice note only plays: it never asks for the microphone.
            let opening = match (&note, warm) {
                (Some(_), _) => open_audio(&self.runtime, false, self.thingy.mics()),
                (None, Some(warm)) => warm,
                (None, None) => open_audio(&self.runtime, true, self.thingy.mics()),
            };
            let Opening {
                heard,
                audio,
                failed,
            } = opening;
            let me = self.clone();
            let tasks = vec![
                self.runtime
                    .spawn(self.clone().pump(id, heard))
                    .abort_handle(),
                self.runtime.spawn(self.clone().tick(id)).abort_handle(),
                self.runtime
                    .spawn(async move {
                        match failed.await {
                            Ok(OpenFailure::Denied(why)) => me.not_opened(id, MIC_DENIED, why),
                            Ok(OpenFailure::Other(why)) => me.not_opened(id, UNAVAILABLE, why),
                            // The engine opened.
                            Err(_) => {}
                        }
                    })
                    .abort_handle(),
            ];
            state.live = Some(Session {
                id,
                live,
                chat,
                fresh: None,
                chat_before: chat,
                title: note.as_ref().map(|(_, title, _)| title.clone()),
                note: note.is_some(),
                notice: None,
                audio,
                stt: None,
                stt_run: 0,
                stt_failures: 0,
                stt_busy: 0,
                finishing: None,
                partial: String::new(),
                steady: String::new(),
                loudest: 0,
                heard_any: false,
                started: now,
                mic_ready: false,
                failure: None,
                reply: 0,
                run: None,
                run_done: true,
                stopping: None,
                own_stop: 0,
                steers: 0,
                reply_text: String::new(),
                resume: None,
                reader: Reader::default(),
                playing: None,
                mic_level: 0.0,
                said: String::new(),
                last_reply: Vec::new(),
                line: None,
                prev: None,
                step: None,
                step_app: None,
                rows: Vec::new(),
                progress: None,
                asks: Asks::default(),
                sheet: false,
                early: None,
                checking: false,
                early_end: None,
                tasks,
                instants: Instants::default(),
                dictating: None,
                ahead: Ahead::default(),
                hears: sharing.is_some(),
                sharing,
                no_mic: false,
                problem: None,
                typed: false,
            });
            card
        };
        // Live mode takes the orb: a notice card still up becomes a banner.
        if let Some(card) = card {
            self.card_gone(card);
        }

        self.watch_escape();
        self.follow_stops(id);
        let plays_note = note.is_some();

        if let Some((note, _, notice)) = note {
            if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
                s.notice = Some(notice);
            }
            self.read_note(id, note);
        }

        self.apply(id, effects);

        // Live mode is a panel to read and type in: the bar. A voice note
        // only plays, by the avatar.
        if !plays_note {
            return self.shell.show_bar(None);
        }

        if self.shell.bar_open() {
            self.shell.put_away_bar();
        }

        self.minimize();
    }

    /// Live mode cannot start without seeing the screen: says what to allow.
    fn cannot_watch(&self, why: ShareError) {
        log::info!("live mode did not start: {why}");
        self.toast_failure(&why.to_string());
        self.shell.notify_text("Live mode", &why.to_string());
    }

    /// The audio did not open: a voice note cannot play, and live mode goes
    /// on with typing.
    fn not_opened(self: &Arc<Self>, id: u64, problem: &str, why: String) {
        {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                return;
            };
            s.no_mic = true;

            if s.note {
                drop(state);
                return self.fail(id, problem, why);
            }
        }

        self.deaf(id, problem, &why);
    }

    fn watch_escape(self: &Arc<Self>) {
        let me = self.clone();
        let stopper = Arc::downgrade(self);
        let watched = self.shell.run_on_main(Box::new(move || {
            // Escape twice or Option+Escape in any app stops the turn, as
            // on the Mac's overlay.
            escape::watch(LIVE_ESCAPE, move || {
                if let Some(me) = stopper.upgrade() {
                    me.stop_now();
                }
            });
            // Only in the bar: Escape in another app or window is not meant
            // for live mode.
            hotkey::watch_escape(move || {
                let focused = me.shell.bar_focused();

                if focused {
                    me.cancel();
                }

                focused
            });
        }));

        if let Err(e) = watched {
            log::warn!("watching Escape: {e}");
        }
    }

    fn unwatch_escape(&self) {
        let unwatch = || {
            hotkey::unwatch_escape();
            escape::unwatch(LIVE_ESCAPE);
        };

        if let Err(e) = self.shell.run_on_main(Box::new(unwatch)) {
            log::warn!("no longer watching Escape: {e}");
        }
    }

    /// Leaves live mode, keeping what was said and telling the user
    /// `failure`. `why` is only logged.
    pub(super) fn fail(self: &Arc<Self>, id: u64, failure: &str, why: String) {
        log::warn!("live mode is unavailable: {why}");
        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            s.failure = Some(failure.into());
        }
        self.input(id, Input::End(Leaving::Failed));
    }

    /// Stops live session `id`'s turn each time the Mac is stopped by
    /// another way than live mode's own: Stop on the overlay, or Escape.
    fn follow_stops(self: &Arc<Self>, id: u64) {
        let Some(desktop) = self.shell.desktop() else {
            return;
        };
        let mut stops = desktop.stops_seen();
        stops.borrow_and_update();
        let me = self.clone();
        let task = self.runtime.spawn(async move {
            while stops.changed().await.is_ok() {
                let seen = *stops.borrow_and_update();
                let own = me
                    .state()
                    .live
                    .as_ref()
                    .filter(|s| s.id == id)
                    .is_some_and(|s| s.own_stop >= seen);

                if !own {
                    me.input(id, Input::Stop);
                }
            }
        });

        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            s.tasks.push(task.abort_handle());
        }
    }

    pub(super) fn leave(&self, id: u64, draft: Option<String>, why: Leaving) {
        let Some(mut session) = self.state().live.take_if(|s| s.id == id) else {
            return;
        };
        session.hush();

        for task in session.tasks.drain(..) {
            task.abort();
        }

        self.unwatch_escape();
        // A chat the server does not have yet would open as "not found".
        let chat = session.known_chat().or_else(|| self.open_chat());

        if let Some(chat) = chat {
            self.thingy.set_session(Some(chat.to_string()));
        }
        // The bar stays on the chat when the user has it up. From the orb,
        // a draft waits in the chat's box for the next time it opens.
        // A panel left while the user works in another app goes, rather than
        // take the keyboard from it.
        let open = self.shell.bar_open();
        let reopen = open && (session.sharing.is_none() || self.shell.bar_focused());

        if open && !reopen {
            self.shell.dismiss_bar();
        }

        self.shell.undock_avatar();
        self.shell.rest_avatar();
        let failure = session.failure.take();

        if !reopen {
            self.notify_left(&session, failure.as_deref(), why, draft.is_some());
        }

        self.emit(LiveEvent::Left {
            draft,
            session: chat.map(|c| c.to_string()),
            quiet: why == Leaving::Quiet,
            failure,
        });
        // Approvals still waiting show as their notifications now, unless
        // the bar stays up on their chat, whose card asks.
        let asks = std::mem::take(&mut session.asks);
        // Dropping the session closes the microphone.
        drop(session);
        let shown = reopen.then(|| self.thingy.session()).flatten();

        for notice in asks.into_notices() {
            if shown.as_deref() != Some(notice.session_id.as_str()) {
                self.shell.notify(&notice);
            }
        }

        if reopen {
            self.shell.show_bar(None);
        }
    }

    /// Live mode in the orb ended on its own: a banner says why, since the
    /// orb is gone. A voice note that could not play shows as its banner.
    fn notify_left(&self, session: &Session, failure: Option<&str>, why: Leaving, kept: bool) {
        if let (Some(notice), Some(_)) = (session.notice.as_deref(), failure) {
            return self.shell.notify(notice);
        }

        let said = match (failure, why) {
            (Some(failure), _) => failure,
            (None, Leaving::Quiet) => QUIET,
            _ => return,
        };
        let body = if kept {
            format!("{said} Your words are kept in the chat.")
        } else {
            said.to_owned()
        };
        self.shell.notify_text("Live mode", &body);
    }

    /// The engine of session `id`, once it opened.
    pub(super) async fn audio(&self, id: u64) -> Option<Arc<Audio>> {
        let mut audio = {
            let state = self.state();
            state.live.as_ref().filter(|s| s.id == id)?.audio.clone()
        };
        let opened = audio.wait_for(Option::is_some).await.ok()?;
        opened.clone()
    }
}
