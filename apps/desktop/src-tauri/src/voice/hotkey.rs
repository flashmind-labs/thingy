//! Tapping Option twice opens the bar, and a third tap starts live mode
//! from anywhere, or leaves it. In the focused bar, holding Option talks
//! until it is let go and two taps start live mode. An AppKit monitor for modifier changes sees
//! Option go down and up in any app, and macOS hands those out without the
//! Input Monitoring permission that watching every key would need. Keys and
//! clicks never reach that monitor, so when Option comes up we ask the event
//! source how long ago the last one was: Option used to type a character or
//! jump a word is not a tap.
//!
//! Only two or three taps open Thingy. A single tap outside live mode does nothing;
//! in live mode it interrupts Thingy or leaves. Outside the focused bar
//! Option alone does nothing, since it is held for menus, Option-drag and
//! Option-click. The same monitor drives both, through `Hold`, and
//! `on_two`, `on_three`, `on_single` and `on_held` decide.

use super::avatar::{Clicked, Clicks};
use std::{
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Longest a tap may be held.
pub const TAP: Duration = Duration::from_millis(220);
/// Longest between two taps.
pub const WINDOW: Duration = Duration::from_millis(300);

/// What the tap reports, stripped of Core Graphics types so the logic can
/// be tested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub enum Input {
    /// Option went down with no other modifier held.
    OptionDown,
    /// Option came up. `since_press` is how long ago a key or mouse button
    /// last went down, in any app.
    OptionUp { since_press: Duration },
    /// Any other key, modifier or click.
    Other,
}

/// What a run of quick Option taps asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapStep {
    Nothing,
    /// Two taps: open or hide the bar.
    Two,
    /// A third tap right after two: what the two did, taken on to live mode.
    Three,
}

/// Counts quick Option taps in a row. Anything else between them, or a
/// long hold, starts over.
#[derive(Debug, Default)]
pub struct Taps {
    down_at: Option<Instant>,
    last_tap: Option<Instant>,
    count: u32,
}

impl Taps {
    pub fn on_event(&mut self, input: Input, now: Instant) -> TapStep {
        match input {
            Input::OptionDown => {
                self.down_at = Some(now);
                TapStep::Nothing
            }
            Input::OptionUp { since_press } => {
                let Some(down) = self.down_at.take() else {
                    return TapStep::Nothing;
                };
                // No press at all since the clock started counts as long ago.
                let pressed = now.checked_sub(since_press);

                if now.duration_since(down) > TAP || pressed.is_some_and(|p| p >= down) {
                    self.forget();
                    return TapStep::Nothing;
                }

                let follows = self.last_tap.is_some_and(|last| {
                    down.duration_since(last) <= WINDOW && pressed.is_none_or(|p| p < last)
                });

                if !follows {
                    self.count = 1;
                    self.last_tap = Some(now);
                    return TapStep::Nothing;
                }
                if self.count >= 2 {
                    // A fourth tap starts a run of its own.
                    self.forget();
                    return TapStep::Three;
                }

                self.count = 2;
                self.last_tap = Some(now);
                TapStep::Two
            }
            Input::Other => {
                self.down_at = None;
                self.forget();
                TapStep::Nothing
            }
        }
    }

    fn forget(&mut self) {
        self.last_tap = None;
        self.count = 0;
    }
}

/// How long Option must be held alone before it counts as held. Longer
/// than a tap, so neither tap of a double tap ever talks.
pub const HOLD: Duration = Duration::from_millis(250);

/// What holding or tapping Option asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldStep {
    Nothing,
    /// Option went down: call `Hold::on_timer` with this press after `HOLD`.
    Wait(u64),
    /// Option is still held alone: listen while it is.
    Start,
    /// Option came up after a clean hold: send what was said.
    Send,
    /// Something else happened during the hold: throw it away.
    Cancel,
    /// Option was tapped once: call `Hold::on_tap_timer` with this press
    /// after `WINDOW`, once a double tap can no longer follow.
    Tap(u64),
    /// The tap stood alone.
    Single,
}

/// Tracks a hold of Option, and a tap that stands alone.
#[derive(Debug, Default)]
pub struct Hold {
    /// The press Option is held for, counted so a late timer from an older
    /// press does nothing.
    press: u64,
    held: bool,
    down_at: Option<Instant>,
    recording_since: Option<Instant>,
    /// When the last single tap ended, until its timer looks at it.
    tapped_at: Option<Instant>,
}

impl Hold {
    pub fn on_event(&mut self, input: Input, now: Instant) -> HoldStep {
        match input {
            Input::OptionDown => {
                self.press += 1;
                self.held = true;
                self.down_at = Some(now);
                self.recording_since = None;
                HoldStep::Wait(self.press)
            }
            Input::OptionUp { since_press } => {
                self.held = false;
                let down = self.down_at.take();
                // A key or click while Option was down means it was used for
                // something else, such as typing a character.
                let pressed = now.checked_sub(since_press);

                if let Some(since) = self.recording_since.take() {
                    return if pressed.is_some_and(|p| p >= since) {
                        HoldStep::Cancel
                    } else {
                        HoldStep::Send
                    };
                }

                let tap = down.is_some_and(|down| {
                    now.duration_since(down) <= TAP && pressed.is_none_or(|p| p < down)
                });

                if !tap {
                    return HoldStep::Nothing;
                }

                self.tapped_at = Some(now);
                HoldStep::Tap(self.press)
            }
            Input::Other => {
                self.held = false;
                self.down_at = None;
                self.tapped_at = None;
                if self.recording_since.take().is_some() {
                    HoldStep::Cancel
                } else {
                    HoldStep::Nothing
                }
            }
        }
    }

    /// `HOLD` after press `press`. `since_press` is how long ago a key or
    /// mouse button last went down: Option held to type a character or jump
    /// a word is not a hold.
    pub fn on_timer(&mut self, press: u64, since_press: Duration, now: Instant) -> HoldStep {
        if press != self.press || !self.held || self.recording_since.is_some() {
            return HoldStep::Nothing;
        }

        let pressed = now.checked_sub(since_press);

        if self
            .down_at
            .is_some_and(|down| pressed.is_some_and(|p| p >= down))
        {
            return HoldStep::Nothing;
        }

        self.recording_since = Some(now);
        HoldStep::Start
    }

    /// `WINDOW` after the tap of press `press`. `since_press` is how long
    /// ago a key or mouse button last went down: typing right after the tap
    /// means Option was part of something else.
    pub fn on_tap_timer(&mut self, press: u64, since_press: Duration, now: Instant) -> HoldStep {
        let Some(tapped) = self.tapped_at else {
            return HoldStep::Nothing;
        };

        if press != self.press || self.held {
            return HoldStep::Nothing;
        }

        self.tapped_at = None;

        if now.checked_sub(since_press).is_some_and(|p| p >= tapped) {
            return HoldStep::Nothing;
        }

        HoldStep::Single
    }

    /// Whether a tap waits for `on_tap_timer`.
    pub fn tapped(&self) -> bool {
        self.tapped_at.is_some()
    }

    /// The last tap was part of two or three, so it does not stand alone.
    pub fn forget_tap(&mut self) {
        self.tapped_at = None;
    }
}

/// What live mode is doing, as Option sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voice {
    Off,
    /// Live mode or push to talk, started from the bar.
    Live,
    /// A voice note being read out, which does not listen.
    Note,
}

/// What a lone tap or a hold of Option does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Nothing,
    /// Talk while Option is held, in the chat the bar shows.
    Start,
    /// Hand the key to live mode: a tap interrupts or leaves, a hold talks.
    Live,
    /// Stop the voice note.
    EndNote,
}

/// What two taps of Option do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Two {
    /// Open the bar, or hide it when it is up behind another app.
    Toggle,
    /// Start live mode in a new chat from the focused bar.
    StartLive,
    /// Bring the bar back over the orb, live mode still running.
    ShowBar,
    /// Leave live mode, or stop the voice note, and open the bar on the chat.
    Leave,
}

/// What a third tap does, after the two before it already acted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Three {
    Nothing,
    /// Start live mode in a new chat.
    StartLive,
    /// Leave live mode.
    Leave,
}

/// Where the bar is, as Option sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bar {
    Hidden,
    /// On screen, behind another app.
    Open,
    /// On screen and taking the keys.
    Focused,
}

impl Bar {
    fn open(self) -> bool {
        self != Self::Hidden
    }
}

/// Two taps.
pub fn on_two(voice: Voice, bar: Bar) -> Two {
    let bar_open = bar.open();

    match voice {
        Voice::Off if bar == Bar::Focused => Two::StartLive,
        Voice::Off => Two::Toggle,
        Voice::Live if !bar_open => Two::ShowBar,
        Voice::Live | Voice::Note => Two::Leave,
    }
}

/// A third tap, given what the two before it did, `after`, so it never
/// undoes them: two taps that started or left live mode leave nothing to
/// do. `can_talk` says whether live mode can start.
pub fn on_three(after: Two, can_talk: bool) -> Three {
    match after {
        Two::Toggle if can_talk => Three::StartLive,
        Two::ShowBar => Three::Leave,
        Two::Toggle | Two::StartLive | Two::Leave => Three::Nothing,
    }
}

/// A lone tap. Outside live mode it does nothing, so a tap is never taken
/// for talking.
pub fn on_single(voice: Voice) -> Act {
    match voice {
        Voice::Off => Act::Nothing,
        Voice::Live => Act::Live,
        Voice::Note => Act::EndNote,
    }
}

/// Option held alone. Outside live mode it only talks in the focused bar.
pub fn on_held(voice: Voice, bar: Bar) -> Act {
    match voice {
        Voice::Off if bar == Bar::Focused => Act::Start,
        Voice::Live => Act::Live,
        // A note never starts listening on its own.
        Voice::Off | Voice::Note => Act::Nothing,
    }
}

/// What a click on the avatar does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    /// Start live mode in a new chat, the avatar as its face.
    StartLive,
    /// As a tap of Option: interrupt Thingy, or leave while listening.
    Tap,
    /// Stop the voice note.
    EndNote,
    /// Open the bar, the avatar beside it.
    OpenBar,
    /// Close the bar the avatar opened, or one already up.
    CloseBar,
    /// Nothing more: the first click of the double click did it all.
    Ignore,
}

/// A click on the avatar. One opens the bar, or closes it when it was up
/// as the click was pressed. A double click starts live mode: a click has
/// no key to hold, so live mode rather than push to talk. The first click
/// of it already opened or closed the bar; starting live mode puts the bar
/// away. In live mode every click acts as a tap.
pub fn on_click(voice: Voice, can_talk: bool, clicked: Clicked) -> Click {
    match (voice, clicked.clicks) {
        (Voice::Off, Clicks::Double) if can_talk => Click::StartLive,
        (Voice::Off, Clicks::Double) => Click::Ignore,
        (Voice::Off, Clicks::Single) if clicked.bar => Click::CloseBar,
        (Voice::Off, Clicks::Single) => Click::OpenBar,
        (Voice::Live, _) => Click::Tap,
        (Voice::Note, _) => Click::EndNote,
    }
}

/// How close the last key or click must be to one Thingy posted to be that one.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const OWN_PRESS_SLACK: Duration = Duration::from_millis(50);

/// When Thingy last posted a key or click of its own, using the Mac for the
/// assistant, in nanoseconds since `own_press_base`; zero for never.
static OWN_PRESS: AtomicU64 = AtomicU64::new(0);

fn own_press_base() -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(Instant::now)
}

/// Thingy is about to post a key or click: the system counts it as a press,
/// but it is not the user's, so it must not cancel a hold of Option.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn posting_press() {
    let nanos = own_press_base().elapsed().as_nanos();
    OWN_PRESS.store(
        u64::try_from(nanos).unwrap_or(u64::MAX).max(1),
        Ordering::Relaxed,
    );
}

/// How soon after one of Thingy's own keys a key in its windows is taken
/// for that key.
const OWN_KEY_ECHO: Duration = Duration::from_millis(300);

/// Whether Thingy posted a key or click just now, so a key its own window
/// sees may be that one, typed into the focused bar.
pub fn posted_just_now() -> bool {
    since_own_press().is_some_and(|since| since < OWN_KEY_ECHO)
}

/// How soon after one of Thingy's own keys a change of Option is taken
/// for that key. Modifier changes come later than keys, so it is longer.
const OWN_MODIFIER_ECHO: Duration = Duration::from_secs(1);

/// Whether a change of Option now is most likely Thingy's own, from a key
/// it posted.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn own_modifier() -> bool {
    since_own_press().is_some_and(|since| since < OWN_MODIFIER_ECHO)
}

/// How long ago Thingy last posted a key or click, if it did.
fn since_own_press() -> Option<Duration> {
    match OWN_PRESS.load(Ordering::Relaxed) {
        0 => None,
        nanos => Some(
            own_press_base()
                .elapsed()
                .saturating_sub(Duration::from_nanos(nanos)),
        ),
    }
}

/// How long ago the user last pressed a key or button, given how long ago
/// any press was, `since_any`, and Thingy's own last one, `since_own`.
/// When the last press was Thingy's, an earlier one of the user's cannot
/// be told, so it counts as long ago.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn user_since_press(since_any: Duration, since_own: Option<Duration>) -> Duration {
    match since_own {
        Some(own) if own <= since_any.saturating_add(OWN_PRESS_SLACK) => Duration::MAX,
        _ => since_any,
    }
}

#[cfg(target_os = "macos")]
mod monitor {
    use super::Input;
    use block2::RcBlock;
    use objc2::{rc::Retained, runtime::AnyObject};
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
    use objc2_core_graphics::{CGEventSource, CGEventSourceStateID, CGEventType};
    use std::{cell::RefCell, ptr::NonNull, rc::Rc, time::Duration};

    const LEFT_OPTION: u16 = 58;
    const RIGHT_OPTION: u16 = 61;
    const ESCAPE: u16 = 53;

    thread_local! {
        /// The Escape monitors while live mode runs. Main thread only.
        static ESCAPE_MONITORS: RefCell<Vec<Retained<AnyObject>>> = const { RefCell::new(Vec::new()) };
    }

    fn input(event: &NSEvent) -> Input {
        let key = event.keyCode();

        if key != LEFT_OPTION && key != RIGHT_OPTION {
            return Input::Other;
        }

        // Thingy's own keys, such as Option in a shortcut it pressed while
        // using the Mac, are not the user tapping Option: two of them would
        // leave live mode.
        if super::own_modifier() {
            return Input::Other;
        }

        let flags = event.modifierFlags();
        let others = NSEventModifierFlags::Command
            | NSEventModifierFlags::Control
            | NSEventModifierFlags::Shift
            | NSEventModifierFlags::Function;
        if flags.intersects(others) {
            Input::Other
        } else if flags.contains(NSEventModifierFlags::Option) {
            Input::OptionDown
        } else {
            Input::OptionUp {
                since_press: since_press(),
            }
        }
    }

    /// How long ago the user last pressed a key or mouse button, in any
    /// app; presses Thingy posted itself do not count.
    pub fn since_press() -> Duration {
        super::user_since_press(since_any_press(), super::since_own_press())
    }

    /// How long ago a key or mouse button last went down, in any app.
    fn since_any_press() -> Duration {
        [
            CGEventType::KeyDown,
            CGEventType::LeftMouseDown,
            CGEventType::RightMouseDown,
            CGEventType::OtherMouseDown,
        ]
        .into_iter()
        .map(|kind| {
            let secs = CGEventSource::seconds_since_last_event_type(
                CGEventSourceStateID::CombinedSessionState,
                kind,
            );
            Duration::try_from_secs_f64(secs).unwrap_or(Duration::MAX)
        })
        .min()
        .unwrap_or(Duration::MAX)
    }

    /// Watches modifier changes in other apps and in our own windows, and
    /// hands each to `each`. Runs on the main thread, which is where AppKit
    /// delivers the events.
    pub fn start(each: impl Fn(Input) + 'static) {
        let on_event = Rc::new(move |event: NonNull<NSEvent>| {
            // SAFETY: AppKit passes a live event for the length of the call.
            let event = unsafe { event.as_ref() };
            each(input(event));
        });

        let global = on_event.clone();
        let global = RcBlock::new(move |event: NonNull<NSEvent>| global(event));
        let local = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            on_event(event);
            // Handing the event back passes it on; returning nothing would
            // swallow every modifier change in our own windows.
            event.as_ptr()
        });
        let global = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
            NSEventMask::FlagsChanged,
            &global,
        );
        // SAFETY: the block always returns the event it was given.
        let local = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::FlagsChanged, &local)
        };

        if global.is_none() {
            log::warn!("macOS refused the Option monitor");
        }
        // The monitors stop when their tokens drop, and they should run for
        // as long as the app does.
        std::mem::forget(global);
        std::mem::forget(local);
    }

    /// Calls `on` when Escape goes down in one of Thingy's windows, until
    /// `unwatch_escape`. Escape in another app never reaches it. `on` says
    /// whether it handled the key; an unhandled Escape goes on to the
    /// window. Call on the main thread.
    pub fn watch_escape(on: impl Fn() -> bool + 'static) {
        let local = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: AppKit passes a live event for the length of the call.
            if unsafe { event.as_ref() }.keyCode() == ESCAPE && on() {
                // Handled: the bar would otherwise act on it again.
                return std::ptr::null_mut();
            }

            event.as_ptr()
        });
        // SAFETY: the block returns the event it was given or nothing.
        let local = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &local)
        };
        let old = ESCAPE_MONITORS.with(|m| m.replace(local.into_iter().collect()));

        for monitor in old {
            remove(&monitor);
        }
    }

    /// Stops watching Escape. Call on the main thread.
    pub fn unwatch_escape() {
        for monitor in ESCAPE_MONITORS.with(RefCell::take) {
            remove(&monitor);
        }
    }

    fn remove(monitor: &AnyObject) {
        // SAFETY: `monitor` is a token `addGlobalMonitorForEventsMatchingMask`
        // returned and that has not been removed yet.
        unsafe { NSEvent::removeMonitor(monitor) };
    }
}

#[cfg(target_os = "macos")]
pub use monitor::{since_press, start, unwatch_escape, watch_escape};

#[cfg(not(target_os = "macos"))]
pub fn start(_: impl Fn(Input) + 'static) {}

#[cfg(not(target_os = "macos"))]
pub fn since_press() -> Duration {
    Duration::MAX
}

#[cfg(not(target_os = "macos"))]
pub fn watch_escape(_: impl Fn() -> bool + 'static) {}

#[cfg(not(target_os = "macos"))]
pub fn unwatch_escape() {}

#[cfg(test)]
#[path = "../tests/voice_hotkey.rs"]
mod tests;
