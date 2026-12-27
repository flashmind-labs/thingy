//! Live mode as a state machine: listening, thinking, speaking and back to
//! listening. It only decides; `voice` opens the microphone, talks to the
//! server and plays the audio for each `Effect`.

use crate::{
    ahead::{Ahead, Correction, Heard},
    command::{Command, goes_on, stops_at_once, stops_turn},
    dictation::{Dictation, dictates},
    turn::{Closed, Turn},
};
use std::time::{Duration, Instant};
use strum::{AsRefStr, Display, IntoStaticStr};

/// Quiet after a phrase before it counts as whole, so a command said on its
/// own is told apart from the start of a sentence.
pub const PHRASE_PAUSE: Duration = Duration::from_millis(1200);
/// Quiet after speech that sends, when pauses send, unless `Live::set_pause`
/// set another.
pub const PAUSE_SEND: Duration = Duration::from_millis(1000);
/// The shortest and longest pause that may send.
const PAUSE_RANGE: (Duration, Duration) = (Duration::from_millis(400), Duration::from_secs(3));
/// Quiet before the bar shows that a pause is about to send.
pub const SOON_AFTER: Duration = Duration::from_millis(300);
/// Live mode stays on until the user leaves; this only ends one left on by
/// mistake, after this long with nothing said.
pub const QUIET_LIMIT: Duration = Duration::from_secs(30 * 60);
/// Fewest words that talk over Thingy, so a cough or a stray word does not.
pub const BARGE_WORDS: usize = 2;
/// Share of the words heard over Thingy that it said itself, in tenths, at
/// or above which they count as its own voice coming back.
const ECHO_TENTHS: usize = 6;

/// How a spoken message ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndMode {
    /// A pause after speech sends it; "send" sends at once.
    Pause,
    /// Only "send" sends; pauses never do.
    Word,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, AsRefStr, IntoStaticStr, Display)]
#[strum(serialize_all = "lowercase")]
pub enum Phase {
    Listening,
    /// Option is held: listening, and letting go sends.
    Holding,
    /// The message went; waiting for the answer. Still listening, but only
    /// for "stop" and "bye".
    Thinking,
    Speaking,
    /// The reply stopped on a tool call that waits for the user's OK, given
    /// on screen. Listening as in `Listening`, but quiet never ends live
    /// mode.
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// Option tapped once.
    Tap,
    Escape,
    /// Option held long enough to talk.
    HoldStart,
    /// Option came up after a hold.
    HoldEnd,
    /// Another key went down during a hold.
    HoldCancel,
    /// The microphone heard sound above the noise.
    Sound,
    /// The user typed a message: it goes at once, stopping a reply under
    /// way. Words being said at the time go in front of it.
    Typed(String),
    /// Another engine heard the user and answers itself: they are still
    /// here, and no words join the turn.
    Engaged,
    /// More words from the transcript.
    Words(String),
    /// The words after the last of `Words` that stayed the same as the
    /// transcript went on, and so will likely settle as they are. Only
    /// clauses that run ahead read them.
    Steady(String),
    /// Time passed; checks pauses.
    Tick,
    /// The turn took a step, such as on the Mac: words said over it from
    /// now on are a new request, not the rest of the last one.
    Acted,
    /// The answer is ready to be spoken.
    ReplyReady,
    /// The message or its answer failed.
    ReplyFailed,
    /// The message never reached the server: its words come back, to send
    /// again.
    NotSent,
    /// Thingy finished speaking.
    SpeakDone,
    /// Thingy starts saying this line aloud, so the words it hears of it
    /// are not taken for the user talking over it.
    Saying(String),
    /// The reply stopped on a tool call that waits for the user's OK, and
    /// everything before it was read out.
    Approval,
    /// The approval the reply waits on was answered: the reply goes on.
    Answered,
    /// Live mode ends for `Leaving`, such as a call taking the audio.
    End(Leaving),
    /// Esc or Cancel: stops the reply Thingy thinks about or speaks and
    /// listens again, with the message that asked for it back in the
    /// words. With no reply going on it leaves, like `Escape`.
    Cancel,
    /// The task on the Mac paused because the user took over the mouse or
    /// keyboard, or no longer is: while it is, "go on" lets it go on rather
    /// than talking over the turn.
    Paused(bool),
    /// Words sent into the running turn with `Effect::Steer` did not reach
    /// it, as it ended first: they go as the next message instead.
    NotSteered(String),
    /// A kill switch outside live mode's words: Escape twice, Option+Escape
    /// or Stop on the overlay. Stops the turn Thingy works on, as "stop"
    /// does; with none going on it does nothing.
    Stop,
}

/// A short note the bar shows when a command was heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, AsRefStr, IntoStaticStr, Display)]
pub enum Toast {
    #[strum(serialize = "Cancelled")]
    Cancelled,
    #[strum(serialize = "Removed last sentence")]
    Scratched,
    #[strum(serialize = "New chat")]
    NewChat,
    #[strum(serialize = "Stopped")]
    Stopped,
    #[strum(serialize = "Repeating")]
    Repeating,
    /// "stop" while nothing plays.
    #[strum(serialize = "Nothing playing · say bye to leave")]
    NothingPlaying,
    #[strum(serialize = "Going on")]
    GoingOn,
    /// Words said over a turn went into it, to change what it does.
    #[strum(serialize = "Noted")]
    Noted,
    /// A dictation ended: what was said is in the field.
    #[strum(serialize = "Typed")]
    Typed,
}

/// Why live mode ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaving {
    /// A key or "bye".
    Asked,
    /// Nothing was said for `QUIET_LIMIT`.
    Quiet,
    /// Another app took the audio, such as a phone call.
    Interrupted,
    /// Live mode could not go on, such as without the microphone.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, AsRefStr, IntoStaticStr, Display)]
#[strum(serialize_all = "lowercase")]
pub enum Effect {
    /// Starts a new transcription, ending one that runs.
    Transcribe,
    /// Ends the transcription.
    #[strum(serialize = "end transcription")]
    EndTranscription,
    Send {
        text: String,
        new_chat: bool,
    },
    /// Speaks the answer that is ready.
    Speak,
    /// Speaks the last answer again.
    Repeat,
    #[strum(serialize = "stop speaking")]
    StopSpeaking,
    /// Stops the reply on the server and drops the rest of its events: the
    /// user interrupted it or left while Thingy was thinking or speaking. The
    /// run may have finished already, which makes it a no-op.
    #[strum(serialize = "cancel reply")]
    CancelReply,
    /// Live mode is over; `draft` is what was said and not sent.
    Leave {
        draft: Option<String>,
        why: Leaving,
    },
    Toast(Toast),
    /// A pause will send after this long, or no longer will.
    Soon(Option<Duration>),
    /// The words changed.
    Show,
    /// The task paused on the Mac goes on.
    #[strum(serialize = "go on")]
    GoOn,
    /// Sends `text` into the turn running, which reads it before its next
    /// step: what it was about to do and what it was saying are dropped.
    /// When the turn ended first, `Input::NotSteered` sends it as a message.
    Steer {
        text: String,
    },
    /// Types `text` into the field that has the keyboard, for a dictation
    /// as it is heard; `done` says it is the last of it.
    Dictate {
        text: String,
        done: bool,
    },
    /// Runs `text`, a whole clause of the turn and an instant command, now
    /// while the user still talks, after the clauses sent ahead before it.
    /// The `Send` that ends the turn carries all of it; what ran is left
    /// out of the message with `rest`.
    Ahead {
        text: String,
    },
    /// The user corrected themselves: the clauses sent ahead that have not
    /// run yet are dropped.
    Retract(Correction),
}

#[derive(Debug)]
pub struct Live {
    phase: Phase,
    mode: EndMode,
    /// Quiet after speech that sends, when pauses send.
    pause: Duration,
    turn: Turn,
    /// Words heard while Thingy thinks or speaks. While it thinks only a
    /// command counts; while it speaks, words it did not say itself talk
    /// over it.
    barge: Turn,
    /// The words of the lines Thingy said aloud in this reply, lowercase.
    echo: Vec<String>,
    /// The last message sent, put back when its reply fails or is
    /// cancelled.
    sent: String,
    /// Started by holding Option, until that first message is sent: nothing
    /// listens unless Option is held. Once a message went, live mode listens
    /// after every reply until the user leaves.
    hold_only: bool,
    /// Last sound or word, for pauses.
    active_at: Instant,
    /// Last word, or the start of listening, for `QUIET_LIMIT`.
    heard_at: Instant,
    new_chat: bool,
    /// Whether a pause may send: off after a command until new words.
    armed: bool,
    soon: bool,
    /// The reply waits on an approval: listening goes to `Waiting`.
    approval: bool,
    /// The turn running took a step.
    acted: bool,
    /// The task on the Mac is paused for the user.
    paused: bool,
    /// Option is held over a paused turn, which goes on if the words say so.
    over_paused: bool,
    over: bool,
    /// Whether "type ..." types as it is heard, which needs the Mac.
    dictates: bool,
    /// The dictation going on.
    dictation: Option<Dictation>,
    /// Whether clauses that are instant commands run as they are heard,
    /// which needs the Mac.
    runs_ahead: bool,
    /// The clauses of this turn sent ahead of its end.
    ahead: Ahead,
    /// The steady words after the settled ones.
    steady: String,
    /// Whether words said over a turn that acted go into it; otherwise they
    /// stop it and are the next message.
    steers: bool,
}

impl Live {
    fn new(phase: Phase, mode: EndMode, now: Instant) -> Self {
        Self {
            phase,
            mode,
            pause: PAUSE_SEND,
            turn: Turn::default(),
            barge: Turn::default(),
            echo: Vec::new(),
            sent: String::new(),
            hold_only: false,
            active_at: now,
            heard_at: now,
            new_chat: false,
            armed: true,
            soon: false,
            approval: false,
            acted: false,
            paused: false,
            over_paused: false,
            over: false,
            dictates: false,
            dictation: None,
            runs_ahead: false,
            ahead: Ahead::default(),
            steady: String::new(),
            steers: true,
        }
    }

    /// Live mode started with a tap: listening.
    pub fn listening(mode: EndMode, now: Instant) -> (Self, Vec<Effect>) {
        (
            Self::new(Phase::Listening, mode, now),
            vec![Effect::Transcribe],
        )
    }

    /// Live mode started by holding Option.
    pub fn holding(mode: EndMode, now: Instant) -> (Self, Vec<Effect>) {
        (
            Self::new(Phase::Holding, mode, now),
            vec![Effect::Transcribe],
        )
    }

    /// Live mode started by holding Option, as push to talk: only the hold
    /// listens, so a hold let go of without a message (a cancel, or nothing
    /// said) leaves nothing listening. Once the hold sends, it is a
    /// conversation: Thingy can be talked over, and after each reply live
    /// mode listens again until the user leaves.
    pub fn hold_to_talk(mode: EndMode, now: Instant) -> (Self, Vec<Effect>) {
        let mut live = Self::new(Phase::Holding, mode, now);
        live.hold_only = true;
        (live, vec![Effect::Transcribe])
    }

    /// Live mode started by a voice note, which the caller plays.
    pub fn speaking(mode: EndMode, now: Instant) -> (Self, Vec<Effect>) {
        (
            Self::new(Phase::Speaking, mode, now),
            vec![Effect::Transcribe],
        )
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Whether live mode only listens while Option is held.
    pub fn hold_only(&self) -> bool {
        self.hold_only
    }

    pub fn set_mode(&mut self, mode: EndMode) {
        self.mode = mode;
    }

    /// Whether "type ..." and "dictate ..." type the words as they are
    /// heard, which needs Thingy to be allowed to use the Mac.
    pub fn set_dictation(&mut self, on: bool) {
        self.dictates = on;
    }

    /// Whether whole clauses that are instant commands run as they are
    /// heard, before the turn ends, which needs Thingy to be allowed to use
    /// the Mac.
    pub fn set_ahead(&mut self, on: bool) {
        self.runs_ahead = on;
    }

    /// Whether words said over a turn that acted go into it, rather than stop
    /// it and go as the next message.
    pub fn set_steers(&mut self, on: bool) {
        self.steers = on;
    }

    /// How long a pause after speech waits before it sends.
    pub fn set_pause(&mut self, pause: Duration) {
        self.pause = pause.clamp(PAUSE_RANGE.0, PAUSE_RANGE.1);
    }

    /// When the user was last heard, by sound or words: where the quiet
    /// that ends a turn starts.
    pub fn last_sound(&self) -> Instant {
        self.active_at
    }

    /// The words of the turn so far, without commands.
    pub fn text(&self) -> String {
        self.turn.text()
    }

    #[cfg(test)]
    pub fn is_over(&self) -> bool {
        self.over
    }

    pub fn input(&mut self, input: Input, now: Instant) -> Vec<Effect> {
        if self.over {
            return Vec::new();
        }

        match (self.phase, input) {
            (_, Input::Escape) => self.leave(Leaving::Asked),
            (_, Input::End(why)) => self.leave(why),
            (Phase::Thinking | Phase::Speaking, Input::Cancel) => self.cancel_reply(now),
            (_, Input::Cancel) => self.leave(Leaving::Asked),
            (Phase::Listening | Phase::Holding | Phase::Waiting, Input::Words(delta)) => {
                self.turn.hear(&delta);
                // The steady words just settled into these.
                self.steady.clear();
                self.active_at = now;
                self.heard_at = now;
                self.armed = true;
                let mut out = self.not_soon();

                if let Some(text) = self.dictate(false) {
                    out.push(Effect::Dictate { text, done: false });
                }

                out.extend(self.run_ahead());
                out.push(Effect::Show);
                out
            }
            (Phase::Listening | Phase::Holding, Input::Steady(steady)) => {
                if steady == self.steady {
                    return Vec::new();
                }

                self.steady = steady;
                self.run_ahead()
            }
            (Phase::Thinking | Phase::Speaking, Input::Words(delta)) => {
                self.barge.hear(&delta);
                self.active_at = now;
                let heard = self.barge.text();

                // "Stop" stops at once, unless it is Thingy's own voice.
                if stops_at_once(&heard) && !self.echoed(&heard) {
                    self.barge.clear();
                    return self.stop(now);
                }

                Vec::new()
            }
            (Phase::Thinking | Phase::Speaking, Input::Stop) => self.stop(now),
            // The user is talking: the words wait in front of what they say.
            (Phase::Holding, Input::NotSteered(text)) => {
                self.turn.restore(&text);
                self.ahead.hold();
                vec![Effect::Show]
            }
            (_, Input::NotSteered(text)) => {
                let mut out = Vec::new();

                if matches!(self.phase, Phase::Thinking | Phase::Speaking) {
                    out = self.interrupt(now);
                }

                self.phase = self.idle();
                // Over new words still coming, they wait for the pause.
                let talking = !self.turn.is_empty();
                self.turn.restore(&text);
                self.ahead.hold();

                if talking {
                    self.armed = true;
                    out.extend([self.resume(), Effect::Show]);
                    return out;
                }

                out.extend(self.send());
                out
            }
            (Phase::Thinking | Phase::Speaking, Input::Acted) => {
                self.acted = true;
                Vec::new()
            }
            (Phase::Thinking | Phase::Speaking, Input::Saying(line)) => {
                self.echo.extend(words(&line));
                Vec::new()
            }
            (_, Input::Typed(text)) => {
                let mut out = match self.phase {
                    Phase::Thinking | Phase::Speaking => self.interrupt(now),
                    Phase::Listening | Phase::Holding | Phase::Waiting => Vec::new(),
                };
                self.heard_at = now;

                // Words put back after a stop or a failure were for the message
                // before, which this one replaces.
                if !self.armed {
                    self.turn.clear();
                }

                self.turn.add(&text);
                out.extend(self.send());
                out
            }
            (_, Input::Sound) => {
                self.active_at = now;
                self.not_soon()
            }
            (_, Input::Engaged) => {
                self.active_at = now;
                self.heard_at = now;
                Vec::new()
            }
            (Phase::Listening | Phase::Waiting, Input::Tick) => self.listening_tick(now),
            (Phase::Thinking | Phase::Speaking, Input::Tick) => self.barge_tick(now),
            (Phase::Listening | Phase::Waiting, Input::Tap) => self.leave(Leaving::Asked),
            (Phase::Listening | Phase::Waiting, Input::HoldStart) => {
                self.phase = Phase::Holding;
                let mut out = self.not_soon();
                // Between holds nothing listened.
                if self.hold_only {
                    out.push(Effect::Transcribe);
                }
                out
            }
            (Phase::Thinking | Phase::Speaking, Input::Tap) => self.stop(now),
            (_, Input::Paused(paused)) => {
                self.paused = paused;
                Vec::new()
            }
            // Holding over a paused turn may only tell it to go on.
            (Phase::Thinking | Phase::Speaking, Input::HoldStart) if self.paused => {
                let mut out = Vec::new();
                if self.phase == Phase::Speaking {
                    out.push(Effect::StopSpeaking);
                }
                self.phase = Phase::Holding;
                self.over_paused = true;
                out.push(Effect::Transcribe);
                out
            }
            (Phase::Thinking | Phase::Speaking, Input::HoldStart) => {
                let mut out = self.interrupt(now);
                self.phase = Phase::Holding;
                out.push(Effect::Transcribe);
                out
            }
            (Phase::Thinking, Input::ReplyReady) => {
                self.phase = Phase::Speaking;
                // It answered: words over it are a new request.
                self.acted = true;
                self.barge.clear();
                self.echo.clear();
                vec![Effect::Speak, Effect::Transcribe]
            }
            (Phase::Thinking | Phase::Speaking, Input::NotSent) => {
                self.listen(now);
                self.restore();
                vec![self.resume(), Effect::Show]
            }
            // The reply ended: with nothing to say aloud, all of it said,
            // or failed.
            (Phase::Thinking | Phase::Speaking, Input::ReplyFailed | Input::SpeakDone) => {
                self.back_to_listening(now)
            }
            (Phase::Thinking | Phase::Speaking, Input::Approval) => {
                self.approval = true;
                self.back_to_listening(now)
            }
            (Phase::Waiting, Input::Answered) => {
                self.approval = false;
                self.phase = Phase::Thinking;
                self.barge.clear();
                let mut out = self.not_soon();
                out.push(Effect::Transcribe);
                out
            }
            // The user is talking: the reply goes on in the chat, unspoken.
            (Phase::Holding, Input::Answered) => {
                self.approval = false;
                Vec::new()
            }
            (Phase::Holding, Input::HoldEnd) => self.hold_end(),
            (Phase::Holding, Input::HoldCancel) => {
                self.turn.clear();
                self.clear_ahead();
                self.dictation = None;
                self.phase = self.idle();
                vec![self.resume(), Effect::Toast(Toast::Cancelled), Effect::Show]
            }
            _ => Vec::new(),
        }
    }

    /// The phase that listens for a new turn.
    fn idle(&self) -> Phase {
        if self.approval {
            Phase::Waiting
        } else {
            Phase::Listening
        }
    }

    /// What the transcription does between turns: a fresh one, so nothing
    /// heard before counts, or none when only a hold listens.
    fn resume(&self) -> Effect {
        if self.hold_only {
            Effect::EndTranscription
        } else {
            Effect::Transcribe
        }
    }

    /// Option came up after a hold: a command said on its own acts, other
    /// words are sent. Either way what follows starts clean.
    fn hold_end(&mut self) -> Vec<Effect> {
        // Over a paused turn: "go on" lets it go on, anything else stops it
        // and goes as the next message.
        if std::mem::take(&mut self.over_paused) {
            if goes_on(&self.turn.text()) {
                self.turn.clear();
                self.paused = false;
                self.phase = Phase::Thinking;
                return vec![Effect::GoOn, Effect::Toast(Toast::GoingOn), Effect::Show];
            }

            let mut out = vec![Effect::CancelReply];
            out.extend(self.hold_end_sent());
            return out;
        }

        self.hold_end_sent()
    }

    /// Option came up: the words go, or the command they are runs.
    fn hold_end_sent(&mut self) -> Vec<Effect> {
        let closed = self.turn.close();
        self.phase = self.idle();
        let mut out = match closed {
            Closed::Command(command) => self.command(command),
            _ if self.turn.is_empty() => vec![Effect::Show],
            _ => return self.send(),
        };
        // Sending, repeating and leaving see to the transcription
        // themselves.
        let handled = out
            .iter()
            .any(|e| matches!(e, Effect::Transcribe | Effect::EndTranscription));
        if !handled {
            out.insert(0, self.resume());
        }
        out
    }

    /// Stops the reply Thingy thinks about or speaks and goes back to the
    /// phase that listens. The caller says what the transcription does.
    fn interrupt(&mut self, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        if self.phase == Phase::Speaking {
            out.push(Effect::StopSpeaking);
        }
        out.push(Effect::CancelReply);
        self.listen(now);
        out
    }

    /// Stops the turn Thingy works on, with nothing sent after it.
    fn stop(&mut self, now: Instant) -> Vec<Effect> {
        let mut out = self.interrupt(now);
        out.push(self.resume());
        out.push(Effect::Toast(Toast::Stopped));
        out
    }

    /// Stops the reply and puts the message that asked for it back.
    fn cancel_reply(&mut self, now: Instant) -> Vec<Effect> {
        let mut out = self.interrupt(now);
        self.restore();
        out.extend([self.resume(), Effect::Toast(Toast::Cancelled), Effect::Show]);
        out
    }

    /// Puts the last message sent back in front of the words, where a
    /// pause does not send it again until more is said.
    fn restore(&mut self) {
        let sent = std::mem::take(&mut self.sent);
        if !sent.is_empty() {
            self.turn.restore(&sent);
            self.ahead.hold();
            self.armed = false;
        }
    }

    /// Back to listening for a new turn, with the pause clocks restarted.
    fn listen(&mut self, now: Instant) {
        self.phase = self.idle();
        self.barge.clear();
        self.echo.clear();
        self.active_at = now;
        self.heard_at = now;
        self.soon = false;
    }

    fn not_soon(&mut self) -> Vec<Effect> {
        if std::mem::take(&mut self.soon) {
            vec![Effect::Soon(None)]
        } else {
            Vec::new()
        }
    }

    fn listening_tick(&mut self, now: Instant) -> Vec<Effect> {
        let quiet = now.saturating_duration_since(self.active_at);

        if self.turn.is_open()
            && quiet >= self.phrase_pause()
            && let Closed::Command(command) = self.turn.close()
        {
            return self.command(command);
        }

        if self.mode == EndMode::Pause && self.armed && !self.turn.is_empty() {
            if quiet >= self.pause {
                return self.send();
            }

            if quiet >= SOON_AFTER && !self.soon {
                self.soon = true;
                return vec![Effect::Soon(Some(self.pause - quiet))];
            }
        }

        if self.phase == Phase::Listening
            && now.saturating_duration_since(self.heard_at) >= QUIET_LIMIT
        {
            return self.leave(Leaving::Quiet);
        }

        Vec::new()
    }

    /// Checks what was said while Thingy thinks or speaks, once the phrase
    /// closed after the same pause that closes one while listening. A stop
    /// phrase stops the turn. Other words, unless they are Thingy's own voice
    /// coming back, stop it too and start the next message, which a pause
    /// then sends as it would any. Push to talk only listens while held, so
    /// there only the stop counts.
    fn barge_tick(&mut self, now: Instant) -> Vec<Effect> {
        let quiet = now.saturating_duration_since(self.active_at);

        // Talking over a turn takes a whole pause, never less than a
        // phrase's: a breath mid-sentence must not cut the turn short.
        if !self.barge.is_open() || quiet < PHRASE_PAUSE.max(self.pause) {
            return Vec::new();
        }

        let closed = self.barge.close();
        let heard = self.barge.text();
        self.barge.clear();
        let ignored = self.hold_only || !self.talks_over(&heard);
        let paused = self.paused && !self.hold_only;

        match barge(closed, &heard, ignored, self.acted, paused) {
            Barge::GoOn => {
                self.paused = false;
                vec![Effect::GoOn, Effect::Toast(Toast::GoingOn)]
            }
            Barge::Stop => self.stop(now),
            Barge::Redirect if !self.steers => {
                let mut out = self.interrupt(now);
                self.turn.restore(&heard);
                out.extend(self.send());
                out
            }
            Barge::Redirect => {
                // The turn goes on, steered: it thinks again on the new words.
                self.phase = Phase::Thinking;
                self.echo.clear();
                vec![Effect::Steer { text: heard }, Effect::Toast(Toast::Noted)]
            }
            Barge::Merge => {
                let last_word = self.active_at;
                let mut out = self.interrupt(now);
                // The message just sent and what followed it go again as one.
                self.turn.restore(&heard);
                self.ahead.hold();
                self.restore();
                self.armed = true;
                self.active_at = last_word;
                out.extend([self.resume(), Effect::Show]);
                out
            }
            Barge::Nothing => Vec::new(),
        }
    }

    /// Quiet after a phrase before it closes. A short pause setting must
    /// not send a lone "stop" as a message, nor wait longer to hear it.
    fn phrase_pause(&self) -> Duration {
        match self.mode {
            EndMode::Pause => PHRASE_PAUSE.min(self.pause),
            EndMode::Word => PHRASE_PAUSE,
        }
    }

    /// The reply ended. The words of a phrase still open that talk over
    /// it are the start of the next message, not lost.
    fn back_to_listening(&mut self, now: Instant) -> Vec<Effect> {
        let heard = self.barge.text();
        let carried = !self.hold_only && self.talks_over(&heard) && !stops_turn(&heard);

        if carried {
            self.turn.restore(&heard);
            self.ahead.hold();
            self.armed = true;
        }

        self.listen(now);
        let mut out = vec![self.resume()];
        if carried {
            out.push(Effect::Show);
        }
        out
    }

    /// Whether every word of `heard` is one Thingy said aloud in this reply.
    fn echoed(&self, heard: &str) -> bool {
        let heard = words(heard);
        !heard.is_empty() && heard.iter().all(|w| self.echo.contains(w))
    }

    /// Whether `heard`, said while Thingy speaks, is the user talking over
    /// it rather than its own voice coming back.
    fn talks_over(&self, heard: &str) -> bool {
        let heard = words(heard);

        if heard.len() < BARGE_WORDS {
            return false;
        }

        let echoed = heard.iter().filter(|w| self.echo.contains(w)).count();
        echoed * 10 < heard.len() * ECHO_TENTHS
    }

    /// A command said while the user talks: both end what they say and
    /// send it, so "stop" works as "send" does.
    fn command(&mut self, command: Command) -> Vec<Effect> {
        match command {
            Command::Send | Command::Stop => self.send(),
        }
    }

    /// What a dictation types now, with the phrase over when `last`.
    fn dictate(&mut self, last: bool) -> Option<String> {
        if !self.dictates {
            return None;
        }

        let said = self.turn.text();

        if self.dictation.is_none() && !dictates(&said) {
            return None;
        }

        self.dictation.get_or_insert_default().update(&said, last)
    }

    /// Runs the clauses heard so far that are whole and instant commands,
    /// or takes back those not run yet after a correction.
    fn run_ahead(&mut self) -> Vec<Effect> {
        if !self.runs_ahead || !matches!(self.phase, Phase::Listening | Phase::Holding) {
            return Vec::new();
        }

        let said = format!("{} {}", self.turn.text(), self.steady);

        match self.ahead.hear(said.trim()) {
            Heard::Run(clauses) => clauses
                .into_iter()
                .map(|text| Effect::Ahead { text })
                .collect(),
            Heard::Retract(correction) => vec![Effect::Retract(correction)],
        }
    }

    /// A new turn starts: no clause of it ran ahead yet.
    fn clear_ahead(&mut self) {
        self.ahead.clear();
        self.steady.clear();
    }

    fn send(&mut self) -> Vec<Effect> {
        let text = self.turn.text();
        let mut out = self.not_soon();

        if text.is_empty() {
            return out;
        }

        // A dictation ends where a message would go: the rest is typed and
        // nothing is sent.
        if self.dictates && (self.dictation.is_some() || dictates(&text)) {
            let rest = self.dictate(true).unwrap_or_default();
            self.dictation = None;
            self.turn.clear();
            self.clear_ahead();
            self.armed = false;
            out.extend([
                Effect::Dictate {
                    text: rest,
                    done: true,
                },
                self.resume(),
                Effect::Toast(Toast::Typed),
                Effect::Show,
            ]);
            return out;
        }

        self.turn.clear();
        self.clear_ahead();
        self.phase = Phase::Thinking;
        // The conversation started: from here live mode listens between turns.
        self.hold_only = false;
        // A new message leaves an approval unanswered.
        self.approval = false;
        self.acted = false;
        self.barge.clear();
        text.clone_into(&mut self.sent);
        // A fresh transcription, so what is heard while Thingy thinks starts
        // clean: only commands count there.
        out.extend([
            Effect::Transcribe,
            Effect::Send {
                text,
                new_chat: std::mem::take(&mut self.new_chat),
            },
        ]);
        out
    }

    fn leave(&mut self, why: Leaving) -> Vec<Effect> {
        self.over = true;
        let draft = Some(self.turn.text()).filter(|t| !t.is_empty());
        let mut out = vec![Effect::EndTranscription];
        if self.phase == Phase::Speaking {
            out.push(Effect::StopSpeaking);
        }
        // Leaving mid-reply stops it on the server too.
        if matches!(self.phase, Phase::Thinking | Phase::Speaking) {
            out.push(Effect::CancelReply);
        }
        out.push(Effect::Leave { draft, why });
        out
    }
}

/// What a phrase said while Thingy works on a turn does to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Barge {
    /// The turn has not acted yet: the user is still saying their request,
    /// so it stops and goes again with these words added.
    Merge,
    /// "stop", "cancel", "para": the turn stops and nothing is sent.
    Stop,
    /// Other words once the turn acted: they go into it and change what
    /// it does, as Benson's steering does.
    Redirect,
    /// Thingy's own voice coming back, a stray word, or words while only
    /// a hold of Option listens.
    Nothing,
    /// "go on" while the turn's task is paused for the user: it goes on.
    GoOn,
}

/// What the phrase that closed as `closed`, with `heard` its words kept,
/// does to the turn running. `ignored` says the words do not talk over it:
/// too few, Thingy's own voice, or push to talk between holds. `acted`
/// says the turn already took a step, and `paused` that its task waits for
/// the user to say go on.
fn barge(closed: Closed, heard: &str, ignored: bool, acted: bool, paused: bool) -> Barge {
    match closed {
        Closed::Command(Command::Stop) => Barge::Stop,
        Closed::Kept if paused && goes_on(heard) => Barge::GoOn,
        Closed::Kept if stops_turn(heard) => Barge::Stop,
        Closed::Kept if ignored => Barge::Nothing,
        Closed::Kept if acted => Barge::Redirect,
        Closed::Kept => Barge::Merge,
        _ => Barge::Nothing,
    }
}

/// The words of `text`, lowercase and without punctuation.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}
