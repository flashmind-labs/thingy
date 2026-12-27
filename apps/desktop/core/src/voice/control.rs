//! Live mode's controls and its loop: taps, Esc, the sheet, the inputs
//! `thingy_live::Live` takes, the effects it asks for, and the orb's view.

use super::{Voice, audio::MicChunk, avatar, event::LiveEvent, hotkey, session::Start};
use crate::{desktop::hands, thingy::Thingy};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use thingy_live::{Effect, EndMode, Input, Phase, Toast as LiveToast};
use thingy_proto::{CancelRun, SteerRun, Steered};
use tokio::{
    sync::mpsc,
    task::JoinHandle,
    time::{interval, sleep},
};
use uuid::Uuid;

/// Whether words still being heard show in `phase`: always, as live mode
/// listens throughout, but while Thingy speaks, when they would mostly be
/// its own voice coming back.
pub(super) fn hearing(phase: Phase) -> bool {
    phase != Phase::Speaking
}

/// How often live mode checks pauses and moves the orb.
const TICK: Duration = Duration::from_millis(50);
/// Loudness above which the microphone counts as hearing someone.
const SOUND_LEVEL: f32 = 0.12;
const MIC_RESTART: &str =
    "The microphone did not open. Allow it for Thingy, then start live mode again.";
const NOTHING_TO_REPEAT: &str = "Nothing to repeat";
/// How long a reply to cancel that has not started yet is looked for,
/// checking every `FIND_RUN_EVERY`.
const FIND_RUN_WAIT: Duration = Duration::from_secs(2);
const FIND_RUN_EVERY: Duration = Duration::from_millis(150);

impl Voice {
    pub(super) fn end_mode(&self) -> EndMode {
        if self.thingy.send_on_pause() {
            EndMode::Pause
        } else {
            EndMode::Word
        }
    }

    /// Whether live mode is on.
    pub fn is_live(&self) -> bool {
        self.state().live.is_some()
    }

    /// What live mode is doing, for the Option keys.
    pub(super) fn voice(&self) -> hotkey::Voice {
        match self.state().live.as_ref() {
            None => hotkey::Voice::Off,
            Some(s) if s.note => hotkey::Voice::Note,
            Some(_) => hotkey::Voice::Live,
        }
    }

    /// Whether session `id` reads a voice note.
    fn is_note(&self, id: u64) -> bool {
        self.state()
            .live
            .as_ref()
            .is_some_and(|s| s.id == id && s.note)
    }

    /// Whether live mode watches the screen, which shows as the panel.
    pub fn is_watching(&self) -> bool {
        self.state()
            .live
            .as_ref()
            .is_some_and(|s| s.sharing.is_some())
    }

    /// Live mode started, or the bar was hidden during it: live mode shows
    /// in the avatar's pill, with what waits for an OK. A voice note only
    /// plays, by the robot.
    pub fn minimize(&self) {
        let (id, note) = match self.state().live.as_mut() {
            Some(s) => {
                // The sheet belongs to the bar.
                s.sheet = false;
                (s.id, s.note)
            }
            None => return,
        };

        self.put_avatar(note);
        // A new avatar has seen nothing yet.
        self.show(id);

        for waiting in self.waiting() {
            self.emit(LiveEvent::Approval(waiting));
        }
    }

    /// Puts live mode's face on screen. The avatar docks at the top of the
    /// screen with what is said and the reply, whether or not the bar is
    /// up; a voice note only plays, by the avatar at its spot.
    pub(super) fn put_avatar(&self, note: bool) {
        let shown = match avatar::live_place(note) {
            avatar::LivePlace::Dock => self.shell.dock_avatar(),
            avatar::LivePlace::Spot => self.shell.show_avatar(),
        };

        if let Err(e) = shown {
            log::warn!("showing the avatar: {e}");
        }
    }

    /// A click on the avatar: opens the bar with the avatar beside it, or
    /// closes it; a double click starts live mode with the bar hidden, the
    /// avatar as its face. In live mode a click acts as a tap of Option.
    pub fn talk(self: &Arc<Self>, clicked: avatar::Clicked) {
        let can_talk = self.thingy.linked();

        match hotkey::on_click(self.voice(), can_talk, clicked) {
            hotkey::Click::StartLive => self.start(Start::Live, None),
            hotkey::Click::Tap => self.input_now(Input::Tap),
            hotkey::Click::EndNote => self.leave_live(),
            hotkey::Click::OpenBar => self.shell.show_bar_for_avatar(),
            hotkey::Click::CloseBar => self.shell.dismiss_bar(),
            hotkey::Click::Ignore => {}
        }
    }

    /// Live mode's view now, for a page that loads after it started.
    pub fn live_view(&self) -> Option<LiveEvent> {
        self.view(None)
    }

    /// Whether the avatar is needed whatever its setting says: live mode
    /// or a notice card shows in it.
    pub fn needs_avatar(&self) -> bool {
        let state = self.state();
        state.live.is_some() || state.card.is_some()
    }

    /// A tap from the bar, such as a click on the orb in the live dock.
    pub fn tap(self: &Arc<Self>) {
        if self.voice() == hotkey::Voice::Note {
            return self.leave_live();
        }

        self.input_now(Input::Tap);
    }

    /// The bar's Live button, like two taps of Option in the bar: starts
    /// live mode in a new chat, or leaves it.
    pub fn toggle_live(self: &Arc<Self>) {
        if self.is_live() {
            return self.leave_live();
        }

        if self.thingy.linked() {
            self.start(Start::Live, None);
        }
    }

    /// Sends `text`, typed in live mode, with what the screen shows. It stops
    /// an answer under way.
    pub fn ask(self: &Arc<Self>, text: String) {
        if text.trim().is_empty() {
            return;
        }

        let id = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| !s.note) else {
                return;
            };
            s.typed = true;
            s.id
        };
        self.input(id, Input::Typed(text));
    }

    /// Turns live mode's hearing on or off. Typing works either way.
    pub fn hear(self: &Arc<Self>, on: bool) {
        let id = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| !s.note) else {
                return;
            };

            // The engine never opened, and only opens as live mode starts.
            let opens = !s.no_mic;
            s.hears = on && opens;
            s.problem = (on && !opens).then(|| MIC_RESTART.to_owned());
            s.stt_failures = 0;
            s.stt_busy = 0;
            s.id
        };

        if self.hears(id) {
            self.transcribe(id);
        } else {
            self.end_transcription(id);
        }

        self.show(id);
    }

    /// Live mode can no longer hear: it says why and goes on with typing.
    /// `why` is only logged.
    pub(super) fn deaf(self: &Arc<Self>, id: u64, problem: &str, why: &str) {
        log::warn!("live {id}: no longer hears: {why}");

        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            s.hears = false;
            s.problem = Some(problem.to_owned());
        }

        self.end_transcription(id);
        self.show(id);
    }

    /// Whether session `id`'s audio engine could not open.
    pub(super) fn has_no_audio(&self, id: u64) -> bool {
        self.state()
            .live
            .as_ref()
            .is_some_and(|s| s.id == id && s.no_mic)
    }

    /// Whether session `id` watches the screen the user shares.
    pub(super) fn watching(&self, id: u64) -> bool {
        self.state()
            .live
            .as_ref()
            .is_some_and(|s| s.id == id && s.sharing.is_some())
    }

    /// Whether session `id` listens to the microphone.
    fn hears(&self, id: u64) -> bool {
        self.state()
            .live
            .as_ref()
            .is_some_and(|s| s.id == id && s.hears)
    }

    /// Leaves live mode, keeping what was said as a draft.
    pub fn leave_live(self: &Arc<Self>) {
        self.input_now(Input::Escape);
    }

    /// Esc or Cancel. Closes the sheet of what to say when it is open.
    /// While a reply is being written or read out, stops it on the server
    /// and listens again with the message that asked for it back in the
    /// words; once it was all written, only stops reading it. Otherwise
    /// leaves, keeping what was said.
    pub fn cancel(self: &Arc<Self>) {
        let input = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut() else {
                return;
            };

            if s.sheet {
                s.sheet = false;
                let id = s.id;
                drop(state);
                return self.show(id);
            }

            let replying = matches!(s.live.phase(), Phase::Thinking | Phase::Speaking);
            if s.note {
                Input::Escape
            } else if replying && s.run_done {
                Input::Tap
            } else {
                Input::Cancel
            }
        };
        self.input_now(input);
    }

    /// Opens or closes the sheet of what to say; `None` toggles it.
    pub fn sheet(&self, open: Option<bool>) {
        let id = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut() else {
                return;
            };
            s.sheet = open.unwrap_or(!s.sheet);
            s.id
        };
        self.show(id);
    }

    /// A kill switch: Escape twice or Option+Escape. The Mac stops first,
    /// here, then the turn stops and its run is cancelled on the server.
    pub fn stop_now(self: &Arc<Self>) {
        log::info!("a kill switch stops the turn");

        match self.shell.desktop() {
            // Its stop follower stops the turn.
            Some(desktop) => desktop.stop(),
            None => self.input_now(Input::Stop),
        }
    }

    /// The task on the Mac paused for the user goes on.
    fn go_on(&self) {
        if let Some(desktop) = self.shell.desktop() {
            desktop.go_on();
        }
    }

    /// Stops what the Mac does for live session `id`'s turn at once: the
    /// action running ends at its next key, the next request is refused.
    fn stop_mac(&self, id: u64) {
        let Some(desktop) = self.shell.desktop() else {
            return;
        };

        // Marked as live mode's own first, so its follower leaves it alone.
        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            s.own_stop = *desktop.stops_seen().borrow() + 1;
        }

        desktop.stop();
    }

    /// Sends `text` into the run answering live session `id`: what plays
    /// now stops, lines queued before it are dropped and the Mac's action
    /// running ends at its next key, while the run goes on to read it. When
    /// the run ended first, or the server cannot take it, it goes as the
    /// next message.
    fn steer(self: &Arc<Self>, id: u64, text: String) {
        let target = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                return;
            };
            s.steers += 1;

            if let Some(audio) = s.audio.borrow().as_ref() {
                audio.stop_playing();
            }

            s.playing = None;
            (!s.run_done && !s.note).then(|| (s.chat, s.run.clone()))
        };
        let Some((chat, run)) = target else {
            return self.input(id, Input::NotSteered(text));
        };

        hands::abort();
        log::info!("live {id}: words said over the turn go into it");
        let me = self.clone();
        let thingy = self.thingy.clone();
        self.runtime.spawn(async move {
            let taken = match find_run(&thingy, chat, run).await {
                Some(run) => match thingy
                    .call(SteerRun {
                        run_id: run,
                        message: text.clone(),
                    })
                    .await
                {
                    Ok(Steered::Taken {}) => true,
                    Ok(Steered::Ended {}) => false,
                    Err(e) => {
                        log::info!("live {id}: the server did not take the words: {e}");
                        false
                    }
                },
                None => false,
            };

            if !taken {
                me.input(id, Input::NotSteered(text));
            }
        });
    }

    /// Cancels run `run` on the server, or the run going on in `chat` when
    /// it had not started yet as far as live mode heard. The next message
    /// waits for it, as the chat takes no new one before.
    fn cancel_run(&self, chat: Option<Uuid>, run: Option<String>) -> JoinHandle<()> {
        let thingy = self.thingy.clone();
        self.runtime.spawn(async move {
            let Some(run) = find_run(&thingy, chat, run).await else {
                return;
            };

            if let Err(e) = thingy.call(CancelRun { id: run }).await {
                log::warn!("cancelling a spoken reply: {e}");
            }
        })
    }

    /// The pause settings changed.
    pub fn set_end_mode(&self) {
        let mode = self.end_mode();
        let pause = Into::<Duration>::into(self.thingy.pause_length());

        if let Some(s) = self.state().live.as_mut() {
            s.live.set_mode(mode);
            s.live.set_pause(pause);
        }
    }

    /// The chat open in the bar, when the user has it up.
    pub(super) fn open_chat(&self) -> Option<Uuid> {
        if !self.shell.bar_open() {
            return None;
        }

        self.thingy.session().and_then(|s| Uuid::parse_str(&s).ok())
    }

    /// Hands `input` to the live session running now.
    pub(super) fn input_now(self: &Arc<Self>, input: Input) {
        let id = self.state().live.as_ref().map(|s| s.id);

        if let Some(id) = id {
            self.input(id, input);
        }
    }

    /// Hands `input` to live session `id` and runs what it asks for.
    pub(super) fn input(self: &Arc<Self>, id: u64, input: Input) {
        let (effects, dropped_hold) = {
            let mut state = self.state();
            let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                return;
            };
            let before = s.live.phase();
            let effects = s.live.input(input, Instant::now());
            let after = s.live.phase();
            let replied = matches!(before, Phase::Thinking | Phase::Speaking);
            // Back to listening from a reply: nothing more is read out.
            if matches!(after, Phase::Listening | Phase::Holding | Phase::Waiting) && replied {
                s.hush();
            }

            let dropped_hold = before == Phase::Holding && after != Phase::Holding;
            (effects, dropped_hold)
        };

        if dropped_hold && !effects.iter().any(|e| matches!(e, Effect::Send { .. })) {
            self.drop_early(id);
        }

        if !effects.is_empty() {
            self.apply(id, effects);
            self.show(id);
        }
    }

    pub(super) fn apply(self: &Arc<Self>, id: u64, effects: Vec<Effect>) {
        // "Repeat that" with nothing to repeat goes back to listening.
        let mut nothing_to_repeat = false;

        for effect in effects {
            log::debug!("live {id}: {}", effect);

            match effect {
                // A voice note is only read out: nothing listens.
                Effect::Transcribe if self.is_note(id) || !self.hears(id) => {}
                // One transcription runs for the whole of live mode: it only
                // opens when none does, such as after a hold let go.
                Effect::Transcribe if self.transcribing(id) => {}
                Effect::Transcribe => self.transcribe(id),
                Effect::EndTranscription => self.end_transcription(id),
                // A new request takes over from a task paused for the user.
                Effect::Send { text, new_chat } => {
                    self.go_on();
                    self.send_or_finish(id, text, new_chat);
                }
                Effect::GoOn => self.go_on(),
                Effect::Steer { text } => self.steer(id, text),
                Effect::Dictate { text, done } => self.dictate(id, text, done),
                Effect::Ahead { text } => self.run_ahead(id, text),
                Effect::Retract(correction) => self.retract_ahead(id, correction),
                // The reader already plays the reply as it comes.
                Effect::Speak => {}
                Effect::Repeat => nothing_to_repeat = !self.repeat(id),
                Effect::StopSpeaking => {
                    if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
                        s.hush();
                    }
                }
                // Interrupting or leaving mid-reply. A voice note has no run,
                // and a run that is over has nothing to stop.
                Effect::CancelReply => {
                    let cancel = self
                        .state()
                        .live
                        .as_mut()
                        .filter(|s| s.id == id && !s.note && !s.run_done)
                        .map(|s| {
                            s.run_done = true;
                            (s.chat, s.run.take())
                        });
                    if let Some((chat, run)) = cancel {
                        // The Mac stops here first, before the server hears.
                        self.stop_mac(id);
                        let stopping = self.cancel_run(chat, run);
                        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
                            s.stopping = Some(stopping);
                        }
                    }
                }
                Effect::Leave { draft, why } => {
                    log::info!("live {id}: leaving, {why:?}");
                    self.leave(id, draft, why);
                }
                Effect::Toast(LiveToast::Repeating) if nothing_to_repeat => {}
                Effect::Toast(toast) => self.toast(toast.as_ref()),
                Effect::Soon(after) => {
                    if after.is_some() {
                        self.expect_turn(id);
                    }

                    self.emit(LiveEvent::Soon {
                        ms: after.map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
                    });
                }
                Effect::Show => {}
            }
        }

        if nothing_to_repeat {
            self.toast(NOTHING_TO_REPEAT);
            self.input(id, Input::SpeakDone);
        }
    }

    /// Shows live mode's view again, as a setting it reads changed.
    pub fn show_now(&self) {
        if let Some(view) = self.view(None) {
            self.emit(view);
        }
    }

    pub(super) fn show(&self, id: u64) {
        if let Some(view) = self.view(Some(id)) {
            self.emit(view);
        }
    }

    /// Live mode's view now, of session `id` or of any session, for an
    /// avatar page that loads after live mode started.
    pub(super) fn view(&self, id: Option<u64>) -> Option<LiveEvent> {
        let pause_sends = self.thingy.send_on_pause();
        let state = self.state();
        let s = state
            .live
            .as_ref()
            .filter(|s| id.is_none_or(|id| s.id == id))?;
        Some(LiveEvent::View {
            phase: Into::<&'static str>::into(s.live.phase()),
            words: s.live.text(),
            // Words that may still change show while the user talks.
            partial: if hearing(s.live.phase()) {
                s.partial.clone()
            } else {
                String::new()
            },
            steady: if hearing(s.live.phase()) {
                s.steady.clone()
            } else {
                String::new()
            },
            line: s.line.clone(),
            prev: s.prev.clone(),
            step: s.step.clone(),
            step_app: s.step_app.clone(),
            reply: s.reply_text.clone(),
            rows: s.rows.clone(),
            progress: s.progress,
            sounds: self.thingy.voice_sounds(),
            ready: s.mic_ready,
            speaking: s.playing.is_some(),
            pause_sends,
            session: s.known_chat().map(|c| c.to_string()),
            title: s.title.clone(),
            hold_only: s.live.hold_only(),
            finishing: s.finishing.is_some(),
            sheet: s.sheet,
            watching: s.sharing.is_some(),
            hears: s.hears,
            problem: s.problem.clone(),
        })
    }

    /// Forwards the microphone: to the transcription while one runs, as
    /// sound for pauses, and as the orb's level.
    pub(super) async fn pump(self: Arc<Self>, id: u64, mut heard: mpsc::Receiver<MicChunk>) {
        while let Some(chunk) = heard.recv().await {
            let first = {
                let mut state = self.state();
                let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                    return;
                };

                // Switched off: nothing heard counts, shows or goes anywhere.
                if !s.hears {
                    s.mic_level = 0.0;
                    continue;
                }

                s.mic_level = chunk.level;
                s.loudest = s.loudest.max(super::audio::peak(&chunk.pcm));
                s.heard_any = true;
                let first = !std::mem::replace(&mut s.mic_ready, true);

                if first {
                    log::info!(
                        "live mode hears {} ms after it started",
                        s.started.elapsed().as_millis()
                    );
                }

                if let Some(stt) = s.stt.as_ref() {
                    // A full queue drops a stretch rather than falling behind.
                    let _ = stt.try_send(chunk.pcm);
                }

                first
            };

            // The capsule turns ready, and its sound plays, only now.
            if first {
                self.show(id);
            }

            if chunk.level >= SOUND_LEVEL {
                self.input(id, Input::Sound);
            }
        }
    }

    /// Checks pauses and sends the orb its level.
    pub(super) async fn tick(self: Arc<Self>, id: u64) {
        let mut every = interval(TICK);

        loop {
            every.tick().await;
            self.input(id, Input::Tick);
            let level = {
                let mut state = self.state();
                let Some(s) = state.live.as_mut().filter(|s| s.id == id) else {
                    return;
                };

                match s.playing.as_ref() {
                    Some(p) => p.played.level_at(p.since.elapsed()),
                    None => {
                        // Fades between microphone stretches.
                        s.mic_level *= 0.85;
                        s.mic_level
                    }
                }
            };
            self.emit(LiveEvent::Level { level });
        }
    }

    /// The reply is on `step`, with `app`, the connected app it uses. A step
    /// taken means words said over the turn from now on are a new request,
    /// not the rest of the last one.
    pub(super) fn set_step(self: &Arc<Self>, id: u64, step: Option<String>, app: Option<String>) {
        let acted = step.is_some();

        if let Some(s) = self.state().live.as_mut().filter(|s| s.id == id) {
            s.step = step;
            s.step_app = app;
        }

        if acted {
            self.input(id, Input::Acted);
        }

        self.show(id);
    }
}

/// Run `run`, or the run going on in `chat` when live mode had not heard
/// it start yet: the message may still be on its way to the server.
async fn find_run(thingy: &Thingy, chat: Option<Uuid>, run: Option<String>) -> Option<String> {
    let chat = match (run, chat) {
        (Some(run), _) => return Some(run),
        (None, Some(chat)) => chat,
        (None, None) => return None,
    };
    let started = Instant::now();

    loop {
        match thingy.active_run(&chat.to_string()).await {
            Ok(Some(run)) => return Some(run),
            Ok(None) if started.elapsed() < FIND_RUN_WAIT => sleep(FIND_RUN_EVERY).await,
            Ok(None) => return None,
            Err(e) => {
                log::warn!("finding the reply: {e}");
                return None;
            }
        }
    }
}
