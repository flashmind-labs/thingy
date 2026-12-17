//! The watcher behind live mode's screen stream on macOS. It runs on a
//! thread of its own with that thread's run loop: an accessibility observer
//! on the app in front says when its windows, focus, titles, values or
//! layout change or a page finished loading, and a picture of the front
//! display every `FRAME_EVERY` catches what accessibility does not say,
//! such as a page drawing or a canvas. Either way the screen is read
//! again, coalesced by `Throttle`, and goes out when it differs; a picture
//! whose pixels changed goes with it.

use super::{
    mac, privacy, tree,
    watch::{self, FRAME_EVERY, FRAME_SIDE, FrameGate, GRID, PUSH_GAP, Throttle},
};
use objc2_application_services::{AXError, AXObserver, AXUIElement};
use objc2_core_foundation::{
    CFRetained, CFRunLoop, CFRunLoopRunResult, CFRunLoopSource, CFString, CFURL,
    kCFRunLoopDefaultMode,
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    ffi::c_void,
    ptr::{self, NonNull},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use thingy_proto::desktop::{Held, Noticed, ScreenUpdate};

/// Elements of the front window searched for its web page.
const WEB_SEARCH_NODES: usize = 400;
/// The shortest the run loop runs between checks.
const MIN_WAIT: Duration = Duration::from_millis(10);

thread_local! {
    /// What the observer noticed on this thread since it was last read.
    static NOTICED: RefCell<Vec<Noticed>> = const { RefCell::new(Vec::new()) };
}

/// Watches until `stop` is set or `push` refuses an update, telling what
/// `held` says holds the next action. Blocks.
pub(super) fn watch(
    max_elements: u32,
    stop: &AtomicBool,
    held: &dyn Fn() -> Option<Held>,
    push: &mut dyn FnMut(ScreenUpdate) -> bool,
) {
    let Some(run_loop) = CFRunLoop::current() else {
        log::warn!("no run loop to watch the screen on");
        return;
    };
    let mut throttle = Throttle::new(PUSH_GAP);
    let mut gate = FrameGate::new(GRID.0);
    // The newest picture whose pixels changed and that has not gone out,
    // and how many went out.
    let mut changed: Option<mac::Shot> = None;
    let mut frames = 0;
    let mut observed: Option<Observed> = None;
    let mut last: Option<ScreenUpdate> = None;
    let mut seq = 0;
    let mut next_frame = Instant::now();
    let mut told_no_frames = false;
    throttle.note(Noticed::Start);
    log::info!("watching the screen for live mode");

    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();

        // Each tick: follow the app in front, and look at the pixels.
        if now >= next_frame {
            next_frame = now + FRAME_EVERY;
            let pid = mac::front_app().and_then(|(app, _)| mac::element_pid(&app));

            if observed.as_ref().map(|observed| observed.pid) != pid {
                throttle.note(Noticed::App);
                observed = pid.and_then(|pid| Observed::new(pid, &run_loop));
            }

            match mac::frame_shot(FRAME_SIDE).and_then(|shot| Ok((shot.grid(GRID)?, shot))) {
                // The first picture of the stream goes with its first screen.
                Ok((grid, shot)) => {
                    if gate.changed(grid) || frames == 0 {
                        throttle.note(Noticed::Pixels);
                        changed = Some(shot);
                    }
                }
                Err(reason) if !told_no_frames => {
                    told_no_frames = true;
                    log::info!("watching the screen without its pixels: {reason}");
                }
                Err(_) => {}
            }
        }

        let now = Instant::now();
        let mut wait = next_frame.saturating_duration_since(now);

        if throttle.waiting() {
            wait = wait.min(throttle.until(now));
        }

        // SAFETY: the default mode is a constant the framework exports.
        let mode = unsafe { kCFRunLoopDefaultMode };
        let wait = wait.max(MIN_WAIT);

        // With no observer, as without Accessibility, the run loop has no
        // source and returns at once: wait the time out instead.
        if CFRunLoop::run_in_mode(mode, wait.as_secs_f64(), true) == CFRunLoopRunResult::Finished {
            std::thread::sleep(wait);
        }

        // Holding the next action, or no longer, goes out at once.
        if held() != last.as_ref().and_then(|last| last.held) {
            throttle.note(Noticed::Held);
        }

        NOTICED.with_borrow_mut(|noticed| {
            for each in noticed.drain(..) {
                throttle.note(each);
            }
        });

        let Some(noticed) = throttle.due(Instant::now()) else {
            continue;
        };
        let Some(mut update) = read(max_elements, last.as_ref(), noticed, seq + 1) else {
            continue;
        };
        update.held = held();

        if let Some(shot) = changed.take() {
            match shot.frame(frames + 1) {
                Ok(frame) => {
                    frames += 1;
                    update.frame = Some(frame);
                }
                Err(reason) => log::debug!("encoding a picture of the screen: {reason}"),
            }
        }

        if update.frame.is_none() && !watch::differs(last.as_ref(), &update) {
            continue;
        }

        seq += 1;

        // What went out is kept without its picture, to compare.
        let pushed = ScreenUpdate {
            frame: update.frame.take(),
            ..update.clone()
        };

        if !push(pushed) {
            break;
        }

        last = Some(update);
    }

    drop(observed);
    log::info!("stopped watching the screen after {seq} updates and {frames} pictures");
}

/// The screen now, on the table of `last` when it lists the same.
fn read(
    max_elements: u32,
    last: Option<&ScreenUpdate>,
    noticed: Vec<Noticed>,
    seq: u64,
) -> Option<ScreenUpdate> {
    let tree = mac::read_screen_unless(max_elements, last.map(|last| &last.tree)).ok()?;
    let (app, _) = mac::front_app()?;
    let focused = mac::attr(&app, "AXFocusedUIElement")
        .and_then(mac::as_element)
        .map(|element| describe(&element));
    let web = mac::attr(&app, "AXFocusedWindow")
        .and_then(mac::as_element)
        .and_then(|window| web_area(&window));
    let url = web.as_deref().and_then(url_of);
    let loading = web
        .as_deref()
        .and_then(|web| mac::bool_attr(web, "AXLoaded"))
        .is_some_and(|loaded| !loaded);
    Some(ScreenUpdate {
        seq,
        tree,
        focused,
        url,
        loading,
        noticed,
        frame: None,
        held: None,
    })
}

/// `element` as a line names it, with the text a field holds.
fn describe(element: &AXUIElement) -> String {
    let role = mac::string_attr(element, "AXRole").unwrap_or_default();
    let subrole = mac::string_attr(element, "AXSubrole");
    let title = mac::string_attr(element, "AXTitle");
    let description = mac::string_attr(element, "AXDescription");
    let name = tree::name(&role, [&title, &description, &None]).unwrap_or_default();
    // A password's text never leaves this Mac.
    let value = mac::string_attr(element, "AXValue")
        .filter(|_| !privacy::private_field(&role, subrole.as_deref(), &name));
    tree::focused(&role, [&title, &description, &value])
}

/// The web page in `window`, when it shows one.
fn web_area(window: &AXUIElement) -> Option<CFRetained<AXUIElement>> {
    let mut queue = VecDeque::from(mac::children(window, "AXChildren"));
    let mut left = WEB_SEARCH_NODES;

    while let Some(node) = queue.pop_front() {
        if mac::string_attr(&node, "AXRole").as_deref() == Some("AXWebArea") {
            return Some(node);
        }

        left = left.checked_sub(1)?;
        queue.extend(mac::children(&node, "AXChildren"));
    }

    None
}

/// The address of the page `web` shows.
fn url_of(web: &AXUIElement) -> Option<String> {
    let value = mac::attr(web, "AXURL")?;

    if let Some(text) = value.downcast_ref::<CFString>() {
        return Some(text.to_string());
    }

    let url = value.downcast_ref::<CFURL>()?;
    Some(url.string().to_string())
}

/// An accessibility observer on one app, its source on the watcher's run loop.
struct Observed {
    pid: i32,
    run_loop: CFRetained<CFRunLoop>,
    source: CFRetained<CFRunLoopSource>,
    _observer: CFRetained<AXObserver>,
}

impl Observed {
    fn new(pid: i32, run_loop: &CFRetained<CFRunLoop>) -> Option<Self> {
        let mut raw: *mut AXObserver = ptr::null_mut();
        // SAFETY: `raw` is a valid out pointer, and the callback is a plain
        // function that lives for the whole program.
        let error = unsafe { AXObserver::create(pid, Some(noticed), NonNull::from(&mut raw)) };
        let raw = NonNull::new(raw).filter(|_| error == AXError::Success)?;
        // SAFETY: a create that succeeded hands over an owned reference.
        let observer = unsafe { CFRetained::from_raw(raw) };
        // SAFETY: making an element for a pid has no preconditions.
        let app = unsafe { AXUIElement::new_application(pid) };

        for name in watch::NOTIFICATIONS {
            let name = CFString::from_static_str(name);
            // SAFETY: the observer, element and name are live; no refcon is
            // passed, as the callback reads nothing from it. An app that
            // does not send a notification refuses it, which is fine.
            let _ = unsafe { observer.add_notification(&app, &name, ptr::null_mut()) };
        }

        // SAFETY: the observer is live and was just created.
        let source = unsafe { observer.run_loop_source() };
        // SAFETY: the default mode is a constant the framework exports.
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
        Some(Self {
            pid,
            run_loop: run_loop.clone(),
            source,
            _observer: observer,
        })
    }
}

impl Drop for Observed {
    fn drop(&mut self) {
        // SAFETY: as in `new`.
        let mode = unsafe { kCFRunLoopDefaultMode };
        self.run_loop.remove_source(Some(&self.source), mode);
    }
}

/// Called on the watcher's run loop for each notification of the app it
/// observes: notes what changed, reading nothing more.
unsafe extern "C-unwind" fn noticed(
    _observer: NonNull<AXObserver>,
    _element: NonNull<AXUIElement>,
    name: NonNull<CFString>,
    _refcon: *mut c_void,
) {
    // SAFETY: the system passes a live name for the length of the call.
    let name = unsafe { name.as_ref() }.to_string();

    if let Some(change) = watch::noticed(&name) {
        NOTICED.with_borrow_mut(|noticed| noticed.push(change));
    }
}
