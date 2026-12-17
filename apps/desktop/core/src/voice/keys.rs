//! The Option key: two taps open the bar or start live mode, a third
//! starts or leaves live mode from anywhere, a hold talks in live mode and
//! records a voice note in the bar outside it, and a single tap acts in live
//! mode.

use super::{
    LIVE_ENABLED, Voice, audio,
    event::{LiveEvent, NoteKey},
    hotkey::{self, Act, Bar, HoldStep, Input as Key, TapStep, WINDOW},
    session::open_audio,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use thingy_live::Input;
use tokio::time::sleep;

/// How long the microphone opened when Option went down stays open for a
/// hold or a tap that never came.
const WARM_FOR: Duration = Duration::from_millis(1500);
/// The press a click on the avatar warms the microphone for; Option's
/// presses count up from 1 and never reach it.
const AVATAR_PRESS: u64 = u64::MAX;

impl Voice {
    /// Every Option change, from the hotkey monitor on the main thread.
    pub fn on_input(self: &Arc<Self>, key: Key) {
        let now = Instant::now();
        let (taps, hold) = {
            let mut state = self.state();
            let hold = state.hold.on_event(key, now);
            let taps = state.taps.on_event(key, now);

            if key == Key::OptionDown {
                // A new press: no voice note left over from a hold that ended unseen.
                state.recording = false;
            }

            if taps != TapStep::Nothing {
                state.hold.forget_tap();
            }
            (taps, hold)
        };

        match taps {
            TapStep::Two => self.on_two_taps(),
            TapStep::Three => self.on_three_taps(),
            TapStep::Nothing => {}
        }
        // Two taps always open the bar. Holding Option talks or records a
        // voice note only with live voice built in and a server: both need it.
        if !(LIVE_ENABLED && self.thingy.linked()) {
            return;
        }

        match hold {
            HoldStep::Wait(press) => {
                let wait = hotkey::hold_for(hotkey::on_held(self.voice(), self.bar()));
                let me = self.clone();
                self.runtime.spawn(async move {
                    sleep(wait).await;
                    me.on_hold_timer(press);
                });
            }
            HoldStep::Send if self.take_recording() => self.note_key(NoteKey::Finish),
            HoldStep::Cancel if self.take_recording() => {
                log::info!("a voice note held on Option was thrown away by {key:?}");
                self.note_key(NoteKey::Cancel);
            }
            HoldStep::Send => self.release(),
            HoldStep::Cancel => {
                // Which key ended the hold, for reports of a hold thrown away.
                log::info!("a hold of Option was cancelled by {key:?}");
                self.input_now(Input::HoldCancel);
            }
            HoldStep::Tap(press) => {
                let me = self.clone();
                self.runtime.spawn(async move {
                    sleep(WINDOW).await;
                    me.on_tap_timer(press);
                });
            }
            HoldStep::Start | HoldStep::Single | HoldStep::Nothing => {}
        }
    }

    /// Two taps: open the bar, or start live mode in a new chat from the
    /// focused bar. Over
    /// the orb they bring the bar back with live mode still running; with
    /// the bar up they leave live mode, and the bar opens on the chat. With
    /// a notice card up they open its chat.
    fn on_two_taps(self: &Arc<Self>) {
        let two = hotkey::on_two(self.voice(), self.bar());
        self.state().two = Some(two);

        match two {
            // A notice card up: two taps open its chat, as Open does.
            hotkey::Two::Toggle if !self.shell.bar_open() && self.open_any_card() => {
                self.cool(None);
            }
            hotkey::Two::Toggle => {
                self.cool(None);
                self.shell.toggle_bar();
            }
            hotkey::Two::ShowBar => {
                self.cool(None);
                self.shell.show_bar(None);
            }
            hotkey::Two::Leave => {
                log::info!("two taps of Option leave live mode");
                self.cool(None);
                self.leave_live();

                if !self.is_live() {
                    self.shell.show_bar(None);
                }
            }
        }
    }

    /// A third tap: start live mode after two taps opened or hid the bar,
    /// or leave it after two taps brought the bar back over the orb. Two
    /// taps that started or left live mode already did what three ask.
    fn on_three_taps(self: &Arc<Self>) {
        let Some(two) = self.state().two.take() else {
            return;
        };

        match hotkey::on_three(two) {
            hotkey::Three::Leave => self.leave_live(),
            hotkey::Three::Nothing => {}
        }
    }

    /// `HOLD` (`NOTE_HOLD` for a voice note) after Option went down: talk,
    /// or record a voice note, while it stays down.
    fn on_hold_timer(self: &Arc<Self>, press: u64) {
        let act = hotkey::on_held(self.voice(), self.bar());
        let (step, tapped) = {
            let mut state = self.state();
            let step = state
                .hold
                .on_timer(press, hotkey::since_press(), Instant::now());

            // Under the same lock, so Option coming up right after finds it.
            if step == HoldStep::Start && act == Act::RecordNote {
                state.recording = true;
            }
            (step, state.hold.tapped())
        };

        if step != HoldStep::Start {
            // Option went with another key: nothing listens. A tap keeps
            // the microphone for the live mode two taps may start.
            if !tapped {
                self.cool(Some(press));
            }

            return;
        }

        match act {
            Act::Live => self.input_now(Input::HoldStart),
            Act::RecordNote => {
                // The bar records through dictation, with its own microphone.
                self.cool(Some(press));
                self.note_key(NoteKey::Start);
            }
            Act::EndNote | Act::Nothing => self.cool(Some(press)),
        }
    }

    /// Whether the hold that just ended recorded a voice note.
    fn take_recording(&self) -> bool {
        std::mem::take(&mut self.state().recording)
    }

    /// Tells the bar what Option asks of its voice note.
    fn note_key(&self, step: NoteKey) {
        self.emit(LiveEvent::NoteKey { step });
    }

    /// A single tap stood alone: interrupt or leave live mode, or stop a
    /// voice note.
    fn on_tap_timer(self: &Arc<Self>, press: u64) {
        let step = self
            .state()
            .hold
            .on_tap_timer(press, hotkey::since_press(), Instant::now());
        if step != HoldStep::Single {
            return self.cool(Some(press));
        }

        match hotkey::on_single(self.voice()) {
            Act::Live => self.input_now(Input::Tap),
            Act::EndNote => self.leave_live(),
            // A lone tap never listens.
            Act::RecordNote | Act::Nothing => self.cool(Some(press)),
        }
    }

    /// Opens the microphone as the avatar is pressed, so the live mode its
    /// click starts hears from the start instead of after the audio engine
    /// opens. Only once the user has allowed the microphone.
    pub fn warm_for_click(self: &Arc<Self>) {
        if !(LIVE_ENABLED && self.thingy.linked()) || !audio::mic_allowed() {
            return;
        }
        {
            let mut state = self.state();

            if state.live.is_some() || state.warm.is_some() {
                return;
            }

            state.warm = Some((
                AVATAR_PRESS,
                open_audio(&self.runtime, true, self.thingy.mics()),
            ));
        }
        let me = self.clone();
        self.runtime.spawn(async move {
            sleep(WARM_FOR).await;
            me.cool(Some(AVATAR_PRESS));
        });
    }

    /// Where the bar is, for the Option keys.
    fn bar(&self) -> Bar {
        if self.shell.bar_focused() {
            Bar::Focused
        } else if self.shell.bar_open() {
            Bar::Open
        } else {
            Bar::Hidden
        }
    }

    /// Closes the microphone opened for press `press`, or for any press.
    fn cool(&self, press: Option<u64>) {
        self.state()
            .warm
            .take_if(|(p, _)| press.is_none_or(|press| *p == press));
    }
}
