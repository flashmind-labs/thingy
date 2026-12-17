//! Dragging and throwing the avatar on the Mac. AppKit delivers the whole
//! gesture in screen points. Convert to the saved physical coordinates only
//! when updating the avatar's placement.
use super::{
    Area, Avatar, AvatarPoint, CELL, CLICK_SLOP, Corner, Edge, MARGIN, Screen, Side, corner_at,
    reduce_motion,
};
use block2::RcBlock;
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier, MainThreadBound, run_on_main};
use objc2::MainThreadOnly;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSEvent, NSEventMask, NSEventType, NSScreen, NSWindow};
use objc2_core_graphics::CGEvent;
use objc2_foundation::NSPoint;
use std::time::Duration;
use std::{cell::RefCell, collections::VecDeque, ptr::NonNull, sync::Arc, time::Instant};

const HALF: f64 = CELL / 2.0;
const INSET: f64 = HALF + MARGIN;
const FRICTION: f64 = 3.2;
type Point = AvatarPoint;

/// What the shell does for the avatar's motion: holds where it is, keeps
/// the spot it settles on, and tells its page when the robot's corner turns.
pub trait Host: Send + Sync + 'static {
    fn avatar(&self) -> &Avatar;
    /// Writes `at` down as the robot's spot.
    fn keep_spot(&self, at: AvatarPoint);
    /// The robot moved to another corner of its window.
    fn turned(&self, corner: Corner);
}

/// Tracks drags and throws of the avatar's `window` natively, on the main
/// thread.
pub fn install(window: &NSWindow, host: Arc<dyn Host>) {
    let number = window.windowNumber();
    let monitor_host = host.clone();
    let drag = RefCell::new(None);
    let handler = RcBlock::new(move |ptr: NonNull<NSEvent>| {
        // SAFETY: AppKit keeps the event alive throughout the local callback.
        let event = unsafe { ptr.as_ref() };

        if event.windowNumber() == number
            && let Some(mtm) = MainThreadMarker::new()
            && let Some(window) = event.window(mtm)
            && let Ok(mut current) = drag.try_borrow_mut()
        {
            track(&monitor_host, &window, event, mtm, &mut current);
        }

        ptr.as_ptr()
    });
    let mask =
        NSEventMask::LeftMouseDown | NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp;
    // SAFETY: AppKit copies the block and calls it on the main thread.
    // The avatar is built once and hidden between uses.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &handler) };
    host.avatar().place().native = monitor.is_some();
}

struct Drag {
    desktop: Desktop,
    offset: Point,
    start: Point,
    samples: VecDeque<(f64, Point)>,
    moved: bool,
}

fn track(
    host: &Arc<dyn Host>,
    window: &NSWindow,
    event: &NSEvent,
    mtm: MainThreadMarker,
    current: &mut Option<Drag>,
) {
    let state = host.avatar();
    let location = window.convertPointToScreen(event.locationInWindow());
    let time = event.timestamp();

    if event.r#type() == NSEventType::LeftMouseDown {
        *current = None;
        let mut place = state.place();
        place.suppress_click = false;

        if place.held() {
            return;
        }

        let frame = window.frame();
        let anchor = anchor(place.corner, frame.size.width, frame.size.height);
        let offset = Point {
            x: anchor.x - event.locationInWindow().x,
            y: event.locationInWindow().y - anchor.y,
        };

        if offset.x.abs() > HALF || offset.y.abs() > HALF {
            return;
        }

        let caught = place.thrown;
        place.suppress_click = caught;
        place.thrown = false;
        place.motion_id += 1;
        let spot = place.spot;
        drop(place);

        if caught && let Some(at) = spot {
            host.keep_spot(at);
        }

        let Some(desktop) = Desktop::read(mtm) else {
            return;
        };
        let start = Point {
            x: location.x + offset.x,
            y: desktop.top - location.y + offset.y,
        };
        *current = Some(Drag {
            desktop,
            offset,
            start,
            samples: VecDeque::from([(time, start)]),
            moved: false,
        });
        return;
    }

    let Some(drag) = current.as_mut() else { return };
    // A queued drag event can refer to an earlier window origin.
    let global = event
        .CGEvent()
        .map(|cg| CGEvent::location(Some(&cg)))
        .unwrap_or_else(|| NSPoint::new(location.x, drag.desktop.top - location.y));
    let pointer = Point {
        x: global.x + drag.offset.x,
        y: global.y + drag.offset.y,
    };
    let up = event.r#type() == NSEventType::LeftMouseUp;
    drag.moved |= (pointer.x - drag.start.x).hypot(pointer.y - drag.start.y) >= CLICK_SLOP;

    if !drag.moved {
        if up {
            *current = None;
        }
        return;
    }

    state.place().suppress_click = true;
    drag.samples.retain(|(t, _)| time - t <= 0.072);
    drag.samples.push_back((time, pointer));
    let at = drag.desktop.limit(pointer, HALF);
    if !drag.desktop.place(host.as_ref(), window, at) {
        *current = None;
        return;
    }

    if up && let Some(drag) = current.take() {
        let velocity = velocity(&drag.samples);
        coast(host.clone(), window, drag.desktop, at, velocity);
    }
}

fn anchor(corner: Corner, width: f64, height: f64) -> Point {
    Point {
        x: if corner.side == Side::Left {
            HALF
        } else {
            width - HALF
        },
        y: if corner.edge == Edge::Bottom {
            HALF
        } else {
            height - HALF
        },
    }
}

fn velocity(samples: &VecDeque<(f64, Point)>) -> Point {
    let still = Point { x: 0., y: 0. };
    let (Some(&(start, a)), Some(&(end, b))) = (samples.front(), samples.back()) else {
        return still;
    };
    let dt = end - start;
    let distance = (b.x - a.x).hypot(b.y - a.y);

    if dt < 0.005
        || distance < 150.0 * dt
        || samples
            .iter()
            .rev()
            .take_while(|(_, p)| (b.x - p.x).hypot(b.y - p.y) <= 2.)
            .any(|(t, _)| end - t >= 0.055)
    {
        return still;
    }

    let factor = (1.0 / dt).min(4600.0 / distance);
    Point {
        x: (b.x - a.x) * factor,
        y: (b.y - a.y) * factor,
    }
}

/// Give the page the same safe work areas when native tracking is unavailable.
/// Its throw animation uses physical pixels.
pub fn throw_screens() -> Option<Vec<Screen>> {
    let desktop = run_on_main(Desktop::read)?;

    Some(
        desktop
            .screens
            .into_iter()
            .map(|(area, scale)| Screen {
                area: Area {
                    x: area.x * scale,
                    y: area.y * scale,
                    width: area.width * scale,
                    height: area.height * scale,
                },
                scale,
            })
            .collect(),
    )
}

struct Desktop {
    top: f64,
    screens: Vec<(Area, f64)>,
}

impl Desktop {
    fn read(mtm: MainThreadMarker) -> Option<Self> {
        let displays = NSScreen::screens(mtm);
        let top = displays.firstObject()?.frame().size.height;
        let screens = displays
            .iter()
            .map(|s| {
                let f = s.visibleFrame();
                let frame = s.frame();
                // The menu bar can hide, but the camera housing still covers the top.
                let safe_top = frame.origin.y + frame.size.height - s.safeAreaInsets().top;
                let visible_top = (f.origin.y + f.size.height).min(safe_top);

                (
                    Area {
                        x: f.origin.x,
                        y: top - visible_top,
                        width: f.size.width,
                        height: visible_top - f.origin.y,
                    },
                    s.backingScaleFactor(),
                )
            })
            .collect();
        Some(Self { top, screens })
    }

    fn nearest(&self, at: Point) -> (Area, f64) {
        let distance = |(a, _): &(Area, f64)| {
            (at.x - at.x.clamp(a.x, a.x + a.width)).hypot(at.y - at.y.clamp(a.y, a.y + a.height))
        };
        self.screens
            .iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .copied()
            .expect("the primary display was present")
    }

    fn limit(&self, at: Point, inset: f64) -> Point {
        let (a, _) = self.nearest(at);
        let on = |x, y| {
            self.screens
                .iter()
                .any(|(area, _)| area.contains(Point { x, y }))
        };
        let x = at.x.clamp(a.x + inset, a.x + a.width - inset);
        let y = at.y.clamp(a.y + inset, a.y + a.height - inset);

        Point {
            x: if x != at.x && on(at.x + (at.x - x).signum() * inset, at.y) {
                at.x
            } else {
                x
            },
            y: if y != at.y && on(at.x, at.y + (at.y - y).signum() * inset) {
                at.y
            } else {
                y
            },
        }
    }

    fn place(&self, host: &dyn Host, window: &NSWindow, at: Point) -> bool {
        let (area, scale) = self.nearest(at);
        let corner = corner_at(at, area);
        let size = window.frame().size;
        let offset = anchor(corner, size.width, size.height);
        let origin = NSPoint::new(at.x - offset.x, self.top - at.y - offset.y);
        let mut place = host.avatar().place();
        if place.held() {
            return false;
        }
        let turned = place.corner != corner;
        place.corner = corner;
        place.spot = Some(Point {
            x: at.x * scale,
            y: at.y * scale,
        });
        place.moves += 1;
        drop(place);

        window.setFrameOrigin(origin);
        if turned {
            host.turned(corner);
        }
        true
    }
}

struct Flight {
    at: Point,
    v: Point,
    landing: Option<Point>,
}

impl Flight {
    fn step(&mut self, desktop: &Desktop, dt: f64) -> bool {
        if self.landing.is_none() {
            let keep = (-FRICTION * dt).exp();
            let travel = (1. - keep) / FRICTION;
            let next = Point {
                x: self.at.x + self.v.x * travel,
                y: self.at.y + self.v.y * travel,
            };
            // Stop at the same margin we save, keeping motion along the edge.
            self.at = desktop.limit(next, INSET);
            let glide = |speed: f64, blocked: f64| {
                if speed * blocked > 0.0 {
                    0.0
                } else {
                    speed * keep
                }
            };
            self.v.x = glide(self.v.x, next.x - self.at.x);
            self.v.y = glide(self.v.y, next.y - self.at.y);

            if self.v.x.hypot(self.v.y) > 12. {
                return false;
            }

            let (a, _) = desktop.nearest(self.at);
            let snap = |p: f64, start: f64, len: f64| {
                if p - start < INSET + 40. {
                    start + INSET
                } else if start + len - p < INSET + 40. {
                    start + len - INSET
                } else {
                    p
                }
            };
            self.landing = Some(Point {
                x: snap(self.at.x + self.v.x / FRICTION, a.x, a.width),
                y: snap(self.at.y + self.v.y / FRICTION, a.y, a.height),
            });
            return false;
        }

        let Some(to) = self.landing else { return false };
        let rate = if (to.x - self.at.x).hypot(to.y - self.at.y) > 4. {
            16.
        } else {
            FRICTION
        };
        let blend = 1. - (-rate * dt).exp();
        self.at.x += (to.x - self.at.x) * blend;
        self.at.y += (to.y - self.at.y) * blend;
        if (to.x - self.at.x).hypot(to.y - self.at.y) < 0.5 {
            self.at = to;
            return true;
        }
        false
    }
}

fn coast(host: Arc<dyn Host>, window: &NSWindow, desktop: Desktop, at: Point, v: Point) {
    if reduce_motion() {
        let spot = host.avatar().place().spot;
        if let Some(p) = spot {
            host.keep_spot(p);
        }
        return;
    }

    let id = {
        let mut place = host.avatar().place();
        place.thrown = true;
        place.motion_id
    };
    let mut flight = Flight {
        at,
        v,
        landing: None,
    };
    let window = MainThreadBound::new(Retained::from(window), window.mtm());

    // An inactive app's run-loop timers can be coalesced. Pace frames
    // outside AppKit and wait for each move so stale frames never queue.
    let mut previous = Instant::now();
    let queue = DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(
        DispatchQoS::UserInteractive,
    ));
    queue.exec_async(move || {
        let interval = Duration::from_secs_f64(1.0 / 120.0);
        loop {
            std::thread::sleep(interval.saturating_sub(previous.elapsed()));
            let finished = run_on_main(|mtm| {
                let state = host.avatar();
                if state.place().motion_id != id {
                    return true;
                }

                let now = Instant::now();
                let dt = now.duration_since(previous).min(Duration::from_millis(20));
                previous = now;
                let done = reduce_motion() || flight.step(&desktop, dt.as_secs_f64());
                if desktop.place(host.as_ref(), window.get(mtm), flight.at) && !done {
                    return false;
                }

                let mut place = state.place();
                place.thrown = false;
                let spot = place.spot;
                drop(place);
                if let Some(p) = spot {
                    host.keep_spot(p);
                }
                true
            });
            if finished {
                break;
            }
        }
    });
}

#[cfg(test)]
#[path = "../../tests/voice/motion.rs"]
mod tests;
