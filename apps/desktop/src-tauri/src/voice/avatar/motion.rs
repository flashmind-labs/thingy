//! AppKit delivers the whole gesture in screen points. Convert to the
//! saved physical coordinates only when updating the avatar's placement.
use super::{
    Area, Avatar, AvatarPoint, CELL, CLICK_SLOP, CORNER_EVENT, Corner, Edge, LABEL, MARGIN, Side,
    corner_at, keep_spot, reduce_motion,
};
use block2::RcBlock;
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier, MainThreadBound, run_on_main};
use objc2::MainThreadOnly;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSEvent, NSEventMask, NSEventType, NSScreen, NSWindow};
use objc2_core_graphics::CGEvent;
use objc2_foundation::NSPoint;
use std::time::Duration;
use std::{cell::RefCell, collections::VecDeque, ptr::NonNull, time::Instant};
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow};

const HALF: f64 = CELL / 2.0;
const FRICTION: f64 = 3.2;
type Point = AvatarPoint;

pub(super) fn install<R: Runtime>(avatar: &WebviewWindow<R>) -> tauri::Result<()> {
    let web = avatar.clone();
    avatar.run_on_main_thread(move || {
        let Ok(raw) = web.ns_window() else { return };
        // SAFETY: Tauri owns this live window on the main thread.
        let number = unsafe { &*raw.cast::<NSWindow>() }.windowNumber();
        let app = web.app_handle().clone();
        let drag = RefCell::new(None);
        let handler = RcBlock::new(move |ptr: NonNull<NSEvent>| {
            // SAFETY: AppKit keeps the event alive throughout the local callback.
            let event = unsafe { ptr.as_ref() };

            if event.windowNumber() == number
                && let Some(mtm) = MainThreadMarker::new()
                && let Some(window) = event.window(mtm)
                && let Ok(mut current) = drag.try_borrow_mut()
            {
                track(&app, &window, event, mtm, &mut current);
            }

            ptr.as_ptr()
        });
        let mask =
            NSEventMask::LeftMouseDown | NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp;
        // SAFETY: AppKit copies the block and calls it on the main thread.
        // The avatar is built once and hidden between uses.
        let monitor =
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &handler) };
        web.state::<Avatar>().place().native = monitor.is_some();
    })
}

struct Drag {
    desktop: Desktop,
    offset: Point,
    start: Point,
    samples: VecDeque<(f64, Point)>,
    moved: bool,
}

fn track<R: Runtime>(
    app: &AppHandle<R>,
    window: &NSWindow,
    event: &NSEvent,
    mtm: MainThreadMarker,
    current: &mut Option<Drag>,
) {
    let state = app.state::<Avatar>();
    let location = window.convertPointToScreen(event.locationInWindow());
    let time = event.timestamp();

    if event.r#type() == NSEventType::LeftMouseDown {
        *current = None;
        let mut place = state.place();
        place.suppress_click = false;

        if place.tab || place.docked.is_some() || place.glide.is_some() {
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
            keep_spot(app, at);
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
    let at = drag.desktop.limit(pointer);
    if !drag.desktop.place(app, window, at) {
        *current = None;
        return;
    }

    if up && let Some(drag) = current.take() {
        let velocity = velocity(&drag.samples);
        coast(app.clone(), window, drag.desktop, at, velocity);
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
                (
                    Area {
                        x: f.origin.x,
                        y: top - f.origin.y - f.size.height,
                        width: f.size.width,
                        height: f.size.height,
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

    fn limit(&self, at: Point) -> Point {
        let (a, _) = self.nearest(at);
        let on = |x, y| {
            self.screens
                .iter()
                .any(|(area, _)| area.contains(Point { x, y }))
        };
        let x = at.x.clamp(a.x + HALF, a.x + a.width - HALF);
        let y = at.y.clamp(a.y + HALF, a.y + a.height - HALF);
        Point {
            x: if x != at.x && on(at.x + (at.x - x).signum() * HALF, at.y) {
                at.x
            } else {
                x
            },
            y: if y != at.y && on(at.x, at.y + (at.y - y).signum() * HALF) {
                at.y
            } else {
                y
            },
        }
    }

    fn place<R: Runtime>(&self, app: &AppHandle<R>, window: &NSWindow, at: Point) -> bool {
        let (area, scale) = self.nearest(at);
        let corner = corner_at(at, area);
        let size = window.frame().size;
        let offset = anchor(corner, size.width, size.height);
        let origin = NSPoint::new(at.x - offset.x, self.top - at.y - offset.y);
        let state = app.state::<Avatar>();
        let mut place = state.place();
        if place.tab || place.docked.is_some() || place.glide.is_some() {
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
        if turned && let Err(error) = app.emit_to(LABEL, CORNER_EVENT, corner) {
            log::debug!("turning the avatar: {error}");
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
            let bound = desktop.limit(next);
            let bounce = |p: f64, edge: f64, speed: &mut f64| {
                *speed *= keep;
                if p == edge {
                    return p;
                }
                *speed *= -0.36;
                edge + (edge - p) * 0.36
            };
            self.at.x = bounce(next.x, bound.x, &mut self.v.x);
            self.at.y = bounce(next.y, bound.y, &mut self.v.y);

            if self.v.x.hypot(self.v.y) > 12. {
                return false;
            }

            let (a, _) = desktop.nearest(self.at);
            let snap = |p: f64, start: f64, len: f64| {
                let inset = HALF + MARGIN;
                if p - start < inset + 40. {
                    start + inset
                } else if start + len - p < inset + 40. {
                    start + len - inset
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

fn coast<R: Runtime>(app: AppHandle<R>, window: &NSWindow, desktop: Desktop, at: Point, v: Point) {
    let state = app.state::<Avatar>();
    if reduce_motion() {
        let spot = state.place().spot;
        if let Some(p) = spot {
            keep_spot(&app, p);
        }
        return;
    }

    let id = {
        let mut place = state.place();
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
                let state = app.state::<Avatar>();
                if state.place().motion_id != id {
                    return true;
                }

                let now = Instant::now();
                let dt = now.duration_since(previous).min(Duration::from_millis(20));
                previous = now;
                let done = reduce_motion() || flight.step(&desktop, dt.as_secs_f64());
                if desktop.place(&app, window.get(mtm), flight.at) && !done {
                    return false;
                }

                let mut place = state.place();
                place.thrown = false;
                let spot = place.spot;
                drop(place);
                if let Some(p) = spot {
                    keep_spot(&app, p);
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
#[path = "../../tests/avatar_motion.rs"]
mod tests;
