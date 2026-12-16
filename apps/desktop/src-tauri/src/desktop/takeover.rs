//! The user taking over while the assistant works: a click, a key, a
//! scroll or a deliberate move of the mouse in any app pauses the task
//! (`Desktop::pause`) before its next action, and saying "go on" lets it go
//! on (`thingy_live::Input::Paused`). A passive AppKit monitor sees the input without taking it from the
//! app it is for; the events Thingy posts itself are left out, as is
//! input right after one of them, which the system may pass on untagged,
//! and Escape, which has its own meaning. Mouse moves count only several
//! in a short while, so a nudge does not pause.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Mouse moves that count as taking over, within `MOVES_WITHIN`.
const MOVES: usize = 3;
const MOVES_WITHIN: Duration = Duration::from_millis(250);

/// A kind of input the user gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Input {
    Click,
    Key,
    Escape,
    Scroll,
    Move,
}

/// Tells taking over from passing input.
#[derive(Debug, Default)]
pub(crate) struct Takeover {
    moves: VecDeque<Instant>,
}

impl Takeover {
    /// The user gave `input` at `now`; whether that takes over. `echo`
    /// says Thingy posted an event of its own just before: the input may
    /// be that one, so it counts for nothing.
    pub(crate) fn input(&mut self, input: Input, now: Instant, echo: bool) -> bool {
        if echo {
            return false;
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
pub(crate) use monitor::{unwatch, watch};

#[cfg(not(target_os = "macos"))]
pub(crate) fn watch(_: impl Fn() + 'static) {}

#[cfg(not(target_os = "macos"))]
pub(crate) fn unwatch() {}

#[cfg(target_os = "macos")]
mod monitor {
    use super::{Input, Takeover};
    use crate::{desktop::mac::OWN_EVENT, voice::hotkey::posted_just_now};
    use block2::RcBlock;
    use objc2::{rc::Retained, runtime::AnyObject};
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventType};
    use objc2_core_graphics::{CGEvent, CGEventField};
    use std::{cell::RefCell, ptr::NonNull, time::Instant};

    const ESCAPE: u16 = 53;

    thread_local! {
        /// The monitor running. Main thread only.
        static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    }

    /// Calls `on_takeover` each time the user takes over, until `unwatch`.
    /// Watching already keeps the monitor. Call on the main thread.
    pub(crate) fn watch(on_takeover: impl Fn() + 'static) {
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

            if !ours && takeover.borrow_mut().input(input, Instant::now(), echo) {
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

    /// Stops watching. Call on the main thread.
    pub(crate) fn unwatch() {
        if let Some(monitor) = MONITOR.with(|m| m.borrow_mut().take()) {
            // SAFETY: the token came from `addGlobalMonitorForEventsMatchingMask`.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
    }
}

#[cfg(test)]
#[path = "../tests/desktop_takeover.rs"]
mod tests;
