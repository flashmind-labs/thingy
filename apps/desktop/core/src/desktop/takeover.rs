//! The user taking over while the assistant works: a click, a key, a
//! scroll or a deliberate move of the mouse in any app pauses the task
//! (`Desktop::pause`) before its next action, and saying "go on" lets it go
//! on (`thingy_live::Input::Paused`). A passive AppKit monitor sees the input without taking it from the
//! app it is for; the events Thingy posts itself are left out, as is
//! input right after one of them, which the system may pass on untagged,
//! and Escape, which has its own meaning. Mouse moves count only several
//! in a short while, so a nudge does not pause. Input aimed at Thingy's own
//! windows never counts (`Aim::Thingy`): a key while one of them has the
//! keyboard, or the pointer over one, such as the bar, the avatar or Stop.
//! Real input comes from no process (pid 0), so where it lands is what
//! tells it apart, not who sent it. A task in the background
//! (`super::background`) leaves the user their own apps: only a click, a
//! key or a scroll on the target app pauses it, and moves never do.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use thingy_proto::desktop::Work;

/// Mouse moves that count as taking over, within `MOVES_WITHIN`.
const MOVES: usize = 3;
const MOVES_WITHIN: Duration = Duration::from_millis(250);

/// A kind of input the user gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Click,
    Key,
    Escape,
    Scroll,
    Move,
}

/// What input was aimed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aim {
    /// One of Thingy's windows: the user is talking to Thingy.
    Thingy,
    /// The app a task in the background works on.
    Target,
    /// Another app.
    Elsewhere,
}

/// Where a background task's target app is for the input: whether it is
/// in front, so has the keyboard, and whether its window is under the
/// pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Target {
    pub front: bool,
    pub under_pointer: bool,
}

/// A window's frame in screen points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Frame {
    fn holds(&self, (x, y): (f64, f64)) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

/// Where `input` was aimed: at Thingy when it is a key while one of
/// Thingy's windows has the keyboard (`keyboard`), or pointer input at
/// `pointer` over one of Thingy's windows that take the mouse (`frames`).
pub fn aim(input: Input, keyboard: bool, pointer: (f64, f64), frames: &[Frame]) -> Aim {
    aim_at(input, keyboard, pointer, frames, Target::default())
}

/// `aim`, telling input on a background task's `target` from input on the
/// user's own apps: a key while the target is in front, pointer input over
/// its window.
pub fn aim_at(
    input: Input,
    keyboard: bool,
    pointer: (f64, f64),
    frames: &[Frame],
    target: Target,
) -> Aim {
    let (ours, on_target) = match input {
        Input::Key | Input::Escape => (keyboard, target.front),
        Input::Click | Input::Scroll | Input::Move => (
            frames.iter().any(|frame| frame.holds(pointer)),
            target.under_pointer,
        ),
    };

    match (ours, on_target) {
        (true, _) => Aim::Thingy,
        (false, true) => Aim::Target,
        (false, false) => Aim::Elsewhere,
    }
}

/// Tells taking over from passing input.
#[derive(Debug, Default)]
pub struct Takeover {
    moves: VecDeque<Instant>,
}

impl Takeover {
    /// The user gave `input` at `now`, aimed at `aim`; whether that takes
    /// over. `echo` says Thingy posted an event of its own just before: the
    /// input may be that one, so it counts for nothing. Neither does input
    /// at Thingy's own windows, moves included.
    /// In the background (`work`), only input on the target counts, and
    /// moves never do.
    pub fn input(&mut self, input: Input, aim: Aim, work: Work, now: Instant, echo: bool) -> bool {
        if echo || aim == Aim::Thingy {
            return false;
        }

        if work == Work::Background {
            return aim == Aim::Target
                && matches!(input, Input::Click | Input::Key | Input::Scroll);
        }

        match input {
            Input::Click | Input::Key | Input::Scroll => true,
            Input::Escape => false,
            Input::Move => {
                self.moves.push_back(now);

                while self
                    .moves
                    .front()
                    .is_some_and(|first| now.duration_since(*first) > MOVES_WITHIN)
                {
                    self.moves.pop_front();
                }

                if self.moves.len() >= MOVES {
                    self.moves.clear();
                    return true;
                }

                false
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use monitor::{unwatch, watch};

#[cfg(not(target_os = "macos"))]
pub fn watch(_: impl Fn() + 'static) {}

#[cfg(not(target_os = "macos"))]
pub fn unwatch() {}

#[cfg(target_os = "macos")]
mod monitor {
    use super::{Aim, Frame, Input, Takeover, Target, aim_at};
    use crate::desktop::{
        background,
        mac::{self, OWN_EVENT},
        presses::posted_just_now,
    };
    use block2::RcBlock;
    use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
    use objc2_app_kit::{NSApplication, NSEvent, NSEventMask, NSEventType};
    use objc2_core_foundation::CGPoint;
    use objc2_core_graphics::{CGEvent, CGEventField};
    use std::{cell::RefCell, ptr::NonNull, time::Instant};
    use thingy_proto::desktop::Work;

    const ESCAPE: u16 = 53;

    thread_local! {
        /// The monitor running. Main thread only.
        static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    }

    /// Calls `on_takeover` each time the user takes over, until `unwatch`.
    /// Watching already keeps the monitor. Call on the main thread.
    pub fn watch(on_takeover: impl Fn() + 'static) {
        if MONITOR.with(|m| m.borrow().is_some()) {
            return;
        }

        let takeover = RefCell::new(Takeover::default());
        let own = i64::from(std::process::id());
        let block = RcBlock::new(move |event: NonNull<NSEvent>| {
            // SAFETY: AppKit passes a live event for the length of the call.
            let event = unsafe { event.as_ref() };
            let input = match event.r#type() {
                NSEventType::LeftMouseDown
                | NSEventType::RightMouseDown
                | NSEventType::OtherMouseDown => Input::Click,
                NSEventType::KeyDown if event.keyCode() == ESCAPE => Input::Escape,
                NSEventType::KeyDown => Input::Key,
                NSEventType::ScrollWheel => Input::Scroll,
                NSEventType::MouseMoved | NSEventType::LeftMouseDragged => Input::Move,
                _ => return,
            };
            // What Thingy posts itself is not the user taking over.
            let source = event.CGEvent().map(|cg| {
                let cg = Some(&*cg);
                (
                    CGEvent::integer_value_field(cg, CGEventField::EventSourceUnixProcessID),
                    CGEvent::integer_value_field(cg, CGEventField::EventSourceUserData),
                )
            });
            let ours = source.is_some_and(|(pid, data)| pid == own || data == OWN_EVENT);
            let echo = posted_just_now();
            let work = background::mode().work;
            let at = event.CGEvent().map(|cg| CGEvent::location(Some(&cg)));
            let aimed = aimed(input, target(input, work, at));

            if !ours
                && takeover
                    .borrow_mut()
                    .input(input, aimed, work, Instant::now(), echo)
            {
                let (pid, data) = source.unwrap_or_default();
                log::info!("the user took over with {input:?}, from process {pid}, tag {data:#x}");
                on_takeover();
            }
        });
        let mask = NSEventMask::LeftMouseDown
            | NSEventMask::RightMouseDown
            | NSEventMask::OtherMouseDown
            | NSEventMask::KeyDown
            | NSEventMask::ScrollWheel
            | NSEventMask::MouseMoved
            | NSEventMask::LeftMouseDragged;
        let monitor = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &block);

        match monitor {
            Some(monitor) => MONITOR.with(|m| *m.borrow_mut() = Some(monitor)),
            None => log::info!("macOS gave no input monitor; the task will not pause for it"),
        }
    }

    /// Where a background task's target is for `input` at `at`, in global
    /// points from the top left. Moves never count in the background, so
    /// they skip the window list.
    fn target(input: Input, work: Work, at: Option<CGPoint>) -> Target {
        let Some(pid) = background::background_target() else {
            return Target::default();
        };

        if work != Work::Background || input == Input::Move {
            return Target::default();
        }

        Target {
            front: mac::front_pid() == Some(pid),
            under_pointer: at
                .and_then(mac::app_window_at)
                .is_some_and(|(owner, _)| owner == pid),
        }
    }

    /// Where `input` was aimed, from Thingy's windows as they are now. The
    /// monitor runs on the main thread, where AppKit lets them be read.
    fn aimed(input: Input, target: Target) -> Aim {
        let Some(mtm) = MainThreadMarker::new() else {
            return Aim::Elsewhere;
        };
        let app = NSApplication::sharedApplication(mtm);
        // A panel such as the bar has the keyboard without Thingy being active.
        let keyboard = app.isActive() || app.keyWindow().is_some();
        // Bottom-left origin, as window frames have it.
        let pointer = NSEvent::mouseLocation();
        // Windows that let clicks through, such as the overlay's ring over
        // the whole display, are not where the pointer lands.
        let frames: Vec<Frame> = app
            .windows()
            .iter()
            .filter(|window| window.isVisible() && !window.ignoresMouseEvents())
            .map(|window| {
                let frame = window.frame();
                Frame {
                    x: frame.origin.x,
                    y: frame.origin.y,
                    width: frame.size.width,
                    height: frame.size.height,
                }
            })
            .collect();

        aim_at(input, keyboard, (pointer.x, pointer.y), &frames, target)
    }

    /// Stops watching. Call on the main thread.
    pub fn unwatch() {
        if let Some(monitor) = MONITOR.with(|m| m.borrow_mut().take()) {
            // SAFETY: the token came from `addGlobalMonitorForEventsMatchingMask`.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
    }
}

#[cfg(test)]
#[path = "../tests/desktop_takeover.rs"]
mod tests;
