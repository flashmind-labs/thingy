//! Escape twice within a second stops the assistant, while it works or
//! while a voice drive runs. A passive AppKit monitor sees Escape go down
//! in other apps without taking it from them; keys the assistant itself
//! types are left out. Each owner has its own monitor.

use std::time::{Duration, Instant};

/// The longest time between the two presses.
pub(crate) const WINDOW: Duration = Duration::from_secs(1);

/// Counts Escape presses: the second within `WINDOW` of the first stops.
#[derive(Debug, Default)]
pub(crate) struct Presses {
    last: Option<Instant>,
}

impl Presses {
    /// Escape went down at `now`; whether that makes two.
    pub(crate) fn press(&mut self, now: Instant) -> bool {
        match self.last.take() {
            Some(last) if now.duration_since(last) <= WINDOW => true,
            _ => {
                self.last = Some(now);
                false
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) use monitor::{unwatch, watch};

#[cfg(not(target_os = "macos"))]
pub(crate) fn watch(_: &'static str, _: impl Fn() + 'static) {}

#[cfg(not(target_os = "macos"))]
pub(crate) fn unwatch(_: &'static str) {}

#[cfg(target_os = "macos")]
mod monitor {
    use super::Presses;
    use block2::RcBlock;
    use objc2::{rc::Retained, runtime::AnyObject};
    use objc2_app_kit::{NSEvent, NSEventMask};
    use objc2_core_graphics::{CGEvent, CGEventField};
    use std::{cell::RefCell, collections::HashMap, ptr::NonNull, time::Instant};

    const ESCAPE: u16 = 53;

    thread_local! {
        /// The monitors running, by owner. Main thread only.
        static MONITORS: RefCell<HashMap<&'static str, Retained<AnyObject>>> = RefCell::new(HashMap::new());
    }

    /// Calls `on_twice` when Escape goes down twice within a second in any
    /// app, until `unwatch(owner)`. An owner already watching keeps its
    /// monitor. Call on the main thread.
    pub(crate) fn watch(owner: &'static str, on_twice: impl Fn() + 'static) {
        if MONITORS.with(|m| m.borrow().contains_key(owner)) {
            return;
        }

        let presses = RefCell::new(Presses::default());
        let own = i64::from(std::process::id());
        let block = RcBlock::new(move |event: NonNull<NSEvent>| {
            // SAFETY: AppKit passes a live event for the length of the call.
            let event = unsafe { event.as_ref() };

            if event.keyCode() != ESCAPE {
                return;
            }
            // The assistant pressing Escape is not the person stopping it.
            let from = event.CGEvent().map(|cg| {
                CGEvent::integer_value_field(Some(&*cg), CGEventField::EventSourceUnixProcessID)
            });

            if from == Some(own) {
                return;
            }

            if presses.borrow_mut().press(Instant::now()) {
                on_twice();
            }
        });
        let monitor =
            NSEvent::addGlobalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block);

        if monitor.is_none() {
            log::info!("macOS gave no Escape monitor; Stop in the overlay still works");
        }

        if let Some(monitor) = monitor {
            MONITORS.with(|m| m.borrow_mut().insert(owner, monitor));
        }
    }

    /// Stops `owner` watching Escape. Call on the main thread.
    pub(crate) fn unwatch(owner: &'static str) {
        if let Some(monitor) = MONITORS.with(|m| m.borrow_mut().remove(owner)) {
            // SAFETY: the token came from `addGlobalMonitorForEventsMatchingMask`.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
    }
}

#[cfg(test)]
#[path = "../tests/desktop_escape.rs"]
mod tests;
