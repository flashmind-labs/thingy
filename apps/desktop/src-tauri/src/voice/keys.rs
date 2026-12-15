//! The Option key: two taps open the bar or start live mode, a third
//! starts or leaves live mode from anywhere, a hold in the bar talks, a single tap acts in live mode, and the microphone opens
//! early as Option goes down in the bar.

use super::{
    LIVE_ENABLED, Voice, audio,
    hotkey::{self, Act, Bar, HOLD, HoldStep, Input as Key, TapStep, WINDOW},
    session::{Start, open_audio},
};
use crate::bar;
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
        // Two taps always open the bar. Holding Option says nothing unless live mode is on and
        // there is a server: talking needs it.
        if !(LIVE_ENABLED && self.thingy.linked()) {
            return;
        }

        match hold {
            HoldStep::Wait(press) => {
                if self.voice() == hotkey::Voice::Off {
                    self.warm_up(press);
                }

                let me = self.clone();
                tauri::async_runtime::spawn(async move {
                    sleep(HOLD).await;
                    me.on_hold_timer(press);
                });
            }
            HoldStep::Send => self.release(),
            HoldStep::Cancel => {
                // Which key ended the hold, for reports of a hold thrown away.
                log::info!("a hold of Option was cancelled by {key:?}");
                self.input_now(Input::HoldCancel);
            }
            HoldStep::Tap(press) => {
                let me = self.clone();
                tauri::async_runtime::spawn(async move {
                    sleep(WINDOW).await;
                    me.on_tap_timer(press);
                });
            }
            HoldStep::Start | HoldStep::Single | HoldStep::Nothing => {}
        }
    }

    /// Two taps: open the bar, or start live mode in the focused bar. Over
    /// the orb they bring the bar back with live mode still running; with
    /// the bar up they leave live mode, and the bar opens on the chat. With
    /// a notice card up they open its chat.
    fn on_two_taps(self: &Arc<Self>) {
        let two = hotkey::on_two(self.voice(), self.bar());
        // Before the taps open or hide the bar, for a third tap.
        let viewed = self.open_chat().or_else(|| self.window_chat());
        {
            let mut state = self.state();
            state.two = Some(two);
            state.viewed = viewed;
        }

        match two {
            // A notice card up: two taps open its chat, as Open does.
            hotkey::Two::Toggle if !bar::is_open(&self.app) && self.open_any_card() => {
                self.cool(None);
            }
            hotkey::Two::Toggle => {
                self.cool(None);
                bar::toggle(&self.app);
            }
            // The microphone warmed by the second tap hears from the start.
            hotkey::Two::StartLive => {
                let chat = self.open_chat();
                self.start(Start::Live, chat);
            }
            hotkey::Two::ShowBar => {
                self.cool(None);
                bar::show(&self.app, None);
            }
            hotkey::Two::Leave => {
                log::info!("two taps of Option leave live mode");
                self.cool(None);
                self.leave_live();

                if !self.is_live() {
                    bar::show(&self.app, None);
                }
            }
        }
    }

    /// A third tap: start live mode after two taps opened or hid the bar,
    /// or leave it after two taps brought the bar back over the orb. Two
    /// taps that started or left live mode already did what three ask.
    fn on_three_taps(self: &Arc<Self>) {
        let (two, viewed) = {
            let mut state = self.state();
            (state.two.take(), state.viewed.take())
        };
        let Some(two) = two else {
            return;
        };

        match hotkey::on_three(two, LIVE_ENABLED && self.thingy.linked()) {
            hotkey::Three::StartLive => {
                // Live mode goes on in the chat the main window showed, or
                // the live chat used lately; it shows in the avatar's pill
                // and the bar goes.
                let chat = self.resume_chat(viewed);
                self.start(Start::Live, chat);
            }
            hotkey::Three::Leave => self.leave_live(),
            hotkey::Three::Nothing => {}
        }
    }

    /// `HOLD` after Option went down: talk while it stays down.
    fn on_hold_timer(self: &Arc<Self>, press: u64) {
        let act = hotkey::on_held(self.voice(), self.bar());
        let (step, tapped) = {
            let mut state = self.state();
            let step = state
                .hold
                .on_timer(press, hotkey::since_press(), Instant::now());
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
            Act::Start => {
                let chat = self.open_chat();
                self.start(Start::Hold, chat);
            }
            Act::EndNote | Act::Nothing => self.cool(Some(press)),
        }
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
            Act::Start | Act::Nothing => self.cool(Some(press)),
        }
    }

    /// Opens the microphone as Option goes down in the focused bar, so a
    /// hold or two taps that follow hear from the start. Only once the user
    /// has allowed the microphone: asking belongs to starting live mode.
    fn warm_up(self: &Arc<Self>, press: u64) {
        if self.bar() != Bar::Focused || !audio::mic_allowed() {
            return;
        }
        {
            let mut state = self.state();

            if state.live.is_some() || state.warm.is_some() {
                return;
            }

            state.warm = Some((press, open_audio(true)));
        }
        let me = self.clone();
        tauri::async_runtime::spawn(async move {
            sleep(WARM_FOR).await;
            me.cool(Some(press));
        });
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

            state.warm = Some((AVATAR_PRESS, open_audio(true)));
        }
        let me = self.clone();
        tauri::async_runtime::spawn(async move {
            sleep(WARM_FOR).await;
            me.cool(Some(AVATAR_PRESS));
        });
    }

    /// Where the bar is, for the Option keys.
    fn bar(&self) -> Bar {
        if bar::is_focused(&self.app) {
            Bar::Focused
        } else if bar::is_open(&self.app) {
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
