//! Desktop control on macOS: ScreenCaptureKit for screenshots, the
//! accessibility API for the tree and for pressing elements, and Core
//! Graphics events for the mouse and keyboard. A click first presses the
//! element (AXPress) or focuses a text field, then goes as mouse events
//! posted to the app that owns the window there, carrying that window's
//! number, which leave the user's pointer alone. Each try is checked
//! against the screen; when none changed anything, as Chrome's pages often
//! drop events posted to their process alone, a real click follows and the
//! pointer goes back. Scrolls go the same way. Each action first brings
//! the app it is for to the front, so keys never go to Thingy's bar.
//! Typing sets a native field's text and checks it landed, else types keys
//! to the app, then real keys, checking each; a web page's field gets real
//! keys first, as pages do not take text set through accessibility as typed.
//! Every call here blocks, so the session runs them off the async workers.

use super::{
    background::{self, Action, Fallback, Place, Route},
    hands::{self, AppWindow, Change, Handled, Hands, Landing, Rect, Spot, Way},
    keys,
    privacy::{self, Layout, Mask, Points, ReadLine},
    tables::{self, Frame, Seen, Tables},
    tree::{self, Node},
};
use block2::RcBlock;
use objc2::{AnyThread, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSApplicationActivationOptions, NSBitmapFormat, NSBitmapImageFileType, NSBitmapImageRep,
    NSImageCompressionFactor, NSRunningApplication, NSWorkspace,
};
use objc2_application_services::{
    AXError, AXIsProcessTrusted, AXIsProcessTrustedWithOptions, AXUIElement, AXValue, AXValueType,
    kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGSize, Type,
};
use objc2_core_graphics::{
    CGDataProvider, CGDirectDisplayID, CGDisplayBounds, CGError, CGEvent, CGEventField,
    CGEventFlags, CGEventTapLocation, CGEventType, CGGetDisplaysWithPoint, CGImage,
    CGMainDisplayID, CGMouseButton, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess,
    CGScrollEventUnit, CGWarpMouseCursorPosition, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGNullWindowID, kCGWindowBounds, kCGWindowLayer, kCGWindowName, kCGWindowNumber,
    kCGWindowOwnerName, kCGWindowOwnerPID,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};
use std::{
    collections::hash_map::DefaultHasher,
    fs::File,
    hash::{Hash, Hasher},
    process::Command,
    ptr::{self, NonNull},
    sync::{Mutex, MutexGuard, PoisonError, mpsc::sync_channel},
    thread::sleep,
    time::{Duration, Instant},
};
use thingy_proto::desktop::{
    ActTiming, Acted, Display, Frame as Picture, KeyPress, Modifier, MouseButton, Permission,
    Permissions, Reply, Request, Screenshot, TableId, Target, Tree, Window,
};

/// How long a screenshot may take.
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(10);
/// JPEG quality, from 0 to 1.
const QUALITY: f64 = 0.7;
/// The most elements read from an app, and how deep; web pages go far.
const MAX_READ: usize = 4000;
const MAX_DEPTH: usize = 40;
/// How long one accessibility call may wait on a busy app.
const AX_TIMEOUT: f32 = 1.0;
/// Text goes in pieces of at most this many UTF-16 units.
const TYPE_CHUNK: usize = 20;
/// A pause between synthetic events, so apps see them in order.
const EVENT_GAP: Duration = Duration::from_millis(15);
const MAX_WINDOWS: usize = 60;
/// How long an app that was just asked for its web content gets to list it.
const WEB_TREE_WAIT: Duration = Duration::from_millis(250);
/// How long a press gets to change the screen before it counts as ignored
/// and a posted click follows, and how often the screen is glanced at then.
const PRESS_CHECK: Duration = Duration::from_millis(600);
const GLANCE_EVERY: Duration = Duration::from_millis(50);
/// Elements of the front window a glance reads.
const GLANCE_NODES: usize = 300;
/// How long text set through accessibility gets to show in the field, and
/// how often it is checked.
const TYPE_CHECK: Duration = Duration::from_millis(200);
const TYPE_CHECK_EVERY: Duration = Duration::from_millis(10);
/// How long typed keys get to show in the field.
const KEYS_CHECK: Duration = Duration::from_millis(400);
/// How long an app brought to the front gets to come there, and how often
/// it is checked.
const FRONT_WAIT: Duration = Duration::from_secs(1);
const FRONT_CHECK_EVERY: Duration = Duration::from_millis(20);
/// How long a scroll gets to move what is under it.
const SCROLL_CHECK: Duration = Duration::from_millis(400);
/// Elements of the front window searched for password fields before a
/// screenshot, and how long the search may take.
const PRIVATE_FIELD_NODES: usize = 1500;
const PRIVATE_FIELD_TIME: Duration = Duration::from_millis(250);
/// Elements of a clicked element's own subtree a check reads.
const CLICK_NODES: usize = 24;
/// How many parents of what is under a clicked point are tried for one
/// that presses.
const PRESS_PARENTS: usize = 4;
/// Marks the events Thingy posts, so watching the user's input leaves them
/// out (`kCGEventSourceUserData`).
pub const OWN_EVENT: i64 = 0x7468_696e;
/// The longest an `Act` waits for the screen to change.
const MAX_SETTLE: Duration = Duration::from_secs(5);
/// How long a screen read for a spoken message stays good while a glance
/// finds nothing changed.
const CACHE_FOR: Duration = Duration::from_secs(20);

/// Every table read, shared by the sessions and the screen sent with a
/// spoken message, whose elements a later session clicks.
static TABLES: Mutex<Tables<Element>> = Mutex::new(Tables::new());
/// Apps already asked to list their web content.
static WEB_ASKED: Mutex<Vec<i32>> = Mutex::new(Vec::new());
/// The last screen read for a spoken message, with the glance taken just
/// before it.
static CACHED: Mutex<Option<Cached>> = Mutex::new(None);

struct Cached {
    glance: u64,
    at: Instant,
    tree: Tree,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An element of a table.
#[derive(Clone)]
pub struct Element {
    ax: CFRetained<AXUIElement>,
    /// Its centre in screen points.
    center: Option<CGPoint>,
    /// How the tree named it, for the reply.
    label: String,
    /// How it looked when read, to tell whether it is still the same.
    seen: Seen,
}

// SAFETY: an AXUIElementRef is an immutable CF object, retained and released
// atomically, and the accessibility API may be called from any thread. The
// tables keep their elements behind a mutex and hand out clones.
unsafe impl Send for Element {}

/// What one desktop session remembers between requests.
pub struct Session {
    /// Screen points per pixel of the last screenshot.
    scale: f64,
    /// Where the last screenshot's display starts, in global points.
    origin: CGPoint,
    /// The table of the session's last tree, which `Target::Element` names.
    last: Option<TableId>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            scale: 1.0,
            origin: CGPoint::new(0.0, 0.0),
            last: None,
        }
    }
}

impl Hands for Session {
    fn handle(&mut self, request: Request) -> Handled {
        match request {
            Request::Screenshot { max_side } => self.screenshot(max_side).into(),
            Request::Tree { max_elements } => self.tree(max_elements).into(),
            Request::Click {
                target,
                button,
                count,
            } => self.click(target, button, count),
            Request::Type { text } => trusted().unwrap_or_else(|| type_text(&text)).into(),
            Request::Key { press } => trusted().unwrap_or_else(|| key(&press)).into(),
            Request::Scroll { at, dx, dy } => self.scroll(at, dx, dy),
            Request::Open { target } => open(&target).into(),
            Request::Windows {} => windows().into(),
            Request::Permissions {} => Reply::Permissions(permissions()).into(),
            Request::Act {
                action,
                settle_ms,
                max_elements,
            } => self.act(*action, settle_ms, max_elements),
            request @ (Request::BrowserTabs {}
            | Request::BrowserOpen { .. }
            | Request::BrowserRead { .. }
            | Request::BrowserFind { .. }
            | Request::BrowserClick { .. }
            | Request::BrowserType { .. }) => {
                super::chrome::handle(request, &super::chrome::osascript).into()
            }
            other => failed(format!("This Mac cannot do {other:?} yet.")).into(),
        }
    }
}

/// Where a click or scroll landed, for the overlay.
fn landed(reply: Reply, at: CGPoint) -> Handled {
    Handled {
        reply,
        at: Some(Spot { x: at.x, y: at.y }),
    }
}

impl Session {
    fn screenshot(&mut self, max_side: u32) -> Reply {
        if !CGPreflightScreenCaptureAccess() {
            return missing(Permission::ScreenRecording);
        }

        // In the background, the target's window alone, even behind the
        // user's: its points map from the window's corner.
        if let Some(pid) = background::background_target() {
            let shot = match behind::window_shot(pid, max_side.clamp(320, 2560), false) {
                Ok(shot) => shot,
                Err(reason) => return failed(reason),
            };
            let shown = shot.display;

            return match shot.frame(0) {
                Ok(picture) => {
                    self.scale = shown.width / f64::from(picture.width.max(1));
                    self.origin = CGPoint::new(shown.x, shown.y);
                    Reply::Screenshot(Screenshot {
                        jpeg: picture.jpeg,
                        width: picture.width,
                        height: picture.height,
                        screen_width: pixels(shown.width) as u32,
                        screen_height: pixels(shown.height) as u32,
                    })
                }
                Err(reason) => failed(reason),
            };
        }

        // The display the front window is on, which may not be the main one.
        let display = front_display();
        let bounds = CGDisplayBounds(display);
        let screen = bounds.size;
        let longest = screen.width.max(screen.height);

        if longest <= 0.0 {
            return failed("The display has no size.");
        }

        let factor = (f64::from(max_side.clamp(320, 2560)) / longest).min(1.0);
        let width = pixels(screen.width * factor);
        let height = pixels(screen.height * factor);

        let shown = Points {
            x: bounds.origin.x,
            y: bounds.origin.y,
            width: screen.width,
            height: screen.height,
        };

        match capture(display, width, height)
            .and_then(|image| masked_jpeg(&image.0, shown, Unread::Send))
        {
            Ok(jpeg) => {
                self.scale = screen.width / width as f64;
                self.origin = bounds.origin;
                Reply::Screenshot(Screenshot {
                    jpeg,
                    width: u32::try_from(width).unwrap_or(u32::MAX),
                    height: u32::try_from(height).unwrap_or(u32::MAX),
                    screen_width: pixels(screen.width) as u32,
                    screen_height: pixels(screen.height) as u32,
                })
            }
            Err(reason) => failed(reason),
        }
    }

    fn tree(&mut self, max_elements: u32) -> Reply {
        match read_screen(max_elements) {
            Ok(tree) => {
                self.last = tree.table;
                Reply::Tree(tree)
            }
            Err(no) => *no,
        }
    }

    /// Runs `action`, then waits up to `settle_ms` for the screen to change
    /// and reads it.
    fn act(&mut self, action: Request, settle_ms: u32, max_elements: u32) -> Handled {
        if !matches!(
            action,
            Request::Click { .. }
                | Request::Type { .. }
                | Request::Key { .. }
                | Request::Scroll { .. }
                | Request::Open { .. }
        ) {
            return failed("Only a click, typing, a key, a scroll or an open can be acted.").into();
        }

        let started = Instant::now();
        let before = glance(None);
        let Handled { reply, at } = self.handle(action);
        let detail = match reply {
            Reply::Done { detail } => detail,
            reply => return Handled { reply, at },
        };
        let acted = Instant::now();
        let wait = Duration::from_millis(u64::from(settle_ms)).min(MAX_SETTLE);
        let changed = settle(before, wait);
        let settled = Instant::now();
        let screen = match read_screen(max_elements) {
            Ok(tree) => {
                self.last = tree.table;
                Some(tree)
            }
            Err(_) => None,
        };
        let ms = |from: Instant, to: Instant| {
            u32::try_from(to.duration_since(from).as_millis()).unwrap_or(u32::MAX)
        };
        let timing = ActTiming {
            act_ms: ms(started, acted),
            settle_ms: ms(acted, settled),
            read_ms: ms(settled, Instant::now()),
        };
        log::info!(
            "acted: {} ms, screen {} after {} ms, read in {} ms",
            timing.act_ms,
            if changed { "changed" } else { "unchanged" },
            timing.settle_ms,
            timing.read_ms
        );
        Handled {
            reply: Reply::Acted(Acted {
                detail,
                screen,
                changed,
                timing,
            }),
            at,
        }
    }

    fn click(&mut self, target: Target, button: MouseButton, count: u8) -> Handled {
        if let Some(no) = trusted() {
            return no.into();
        }

        let count = count.clamp(1, 3);
        let left_once = button == MouseButton::Left && count == 1;

        if let Target::Element { index } | Target::Ref { index, .. } = target {
            let element = match self.element(target) {
                Ok(element) => element,
                Err(reason) => return failed(reason).into(),
            };
            let label = element.label.clone();
            let center = element.center;

            if let Some(pid) = element_pid(&element.ax) {
                bring_front(pid, window_of_element(&element.ax).as_deref());
            }

            log::info!(
                "click [{index}] {} {label}, frame {}, at {}",
                element.seen.role,
                element.seen.frame.map_or_else(
                    || "none".to_owned(),
                    |f| format!("{:.0},{:.0} {:.0}x{:.0}", f.x, f.y, f.width, f.height)
                ),
                center.map_or_else(
                    || "no point".to_owned(),
                    |c| format!("{:.0},{:.0}", c.x, c.y)
                )
            );
            let landed_or = |reply: Reply| match center {
                Some(center) => landed(reply, center),
                None => reply.into(),
            };
            // Some apps answer a press as done and do nothing, such as web
            // views with their own buttons: when nothing changes, a posted
            // click follows.
            let mut pressed = false;

            if left_once {
                match press(&element.ax, 0) {
                    Pressed::Changed => {
                        return landed_or(done(format!("Pressed [{index}] {label}.")));
                    }
                    Pressed::Focused => {
                        return landed_or(done(format!("Focused [{index}] {label}.")));
                    }
                    Pressed::Unchanged => pressed = true,
                    Pressed::Refused => {}
                }
            }

            let Some(center) = center else {
                return match pressed {
                    true => done(format!("Pressed [{index}] {label}; nothing changed.")).into(),
                    false => {
                        failed(format!("Element {index} has no place on screen to click.")).into()
                    }
                };
            };
            let Some(pid) = element_pid(&element.ax).filter(|pid| !own_pid(*pid)) else {
                return failed(format!("[{index}] {label} belongs to no app to click.")).into();
            };
            let what = format!("[{index}] {label}");
            let area = element.seen.frame.map(|f| Rect {
                x: f.x,
                y: f.y,
                width: f.width,
                height: f.height,
            });
            let real_first =
                hands::real_click_first(Some(element.seen.role.as_str()), in_web_page(&element.ax));
            let (clicked, at) = click_with(
                pid,
                center,
                button,
                count,
                Some(&element.ax),
                area,
                real_first,
            );
            let reply = match clicked {
                Clicked::Refused(refusal) => failed(refusal.reason(
                    &format!("click {what}"),
                    &app_name(pid).unwrap_or_else(|| "the app".to_owned()),
                )),
                Clicked::Covered if pressed => done(format!(
                    "Pressed {what}; nothing changed, and Thingy's own window covers it, so it \
                     was not clicked."
                )),
                Clicked::Covered => failed(format!(
                    "Thingy's own window covers {what}, so it cannot be clicked."
                )),
                clicked => done(clicked.detail(&what, pressed, !real_first)),
            };
            return landed(reply, at);
        }

        let point = match self.point(target) {
            Ok(point) => point,
            Err(reason) => return failed(reason).into(),
        };
        let Some(pid) = app_for(point) else {
            return failed(match background::background_target() {
                Some(_) => {
                    "That point is outside the window of the app Thingy works on in the background."
                }
                None => "No app's window is at that point.",
            })
            .into();
        };
        let what = format!("at {:.0},{:.0} points", point.x, point.y);
        let hit = element_at(pid, point);
        bring_front(pid, hit.as_deref().and_then(window_of_element).as_deref());
        log::info!(
            "click {what}, on {}",
            hit.as_deref()
                .and_then(|hit| string_attr(hit, "AXRole"))
                .unwrap_or_else(|| "nothing".to_owned())
        );
        let mut pressed = false;

        // What is under the point, pressed or focused as an element would be.
        if left_once && let Some(hit) = &hit {
            match press(hit, PRESS_PARENTS) {
                Pressed::Changed | Pressed::Focused => {
                    return landed(done(format!("Clicked {what}.")), point);
                }
                Pressed::Unchanged => pressed = true,
                Pressed::Refused => {}
            }
        }

        // A point names no element to move to when Thingy covers it.
        let real_first = hit.as_deref().is_some_and(|hit| {
            hands::real_click_first(string_attr(hit, "AXRole").as_deref(), in_web_page(hit))
        });
        let (clicked, at) = click_with(pid, point, button, count, hit.as_deref(), None, real_first);
        let reply = match clicked {
            Clicked::Refused(refusal) => failed(refusal.reason(
                &format!("click {what}"),
                &app_name(pid).unwrap_or_else(|| "the app".to_owned()),
            )),
            Clicked::Covered => {
                failed("Thingy's own window covers that point, so it cannot be clicked.")
            }
            clicked => done(clicked.detail(&what, pressed, !real_first)),
        };
        landed(reply, at)
    }

    /// Scrolls with events posted to the app alone, then, when nothing
    /// under the point moved, with a real scroll there, the pointer going
    /// back after. Fails when neither moved anything.
    fn scroll(&mut self, at: Option<Target>, dx: i32, dy: i32) -> Handled {
        if let Some(no) = trusted() {
            return no.into();
        }

        // Where it scrolls: the target, else the middle of the front window.
        let (point, shown) = match at {
            Some(target) => match self.point(target) {
                Ok(point) => (point, true),
                Err(reason) => return failed(reason).into(),
            },
            None => match front_window_center() {
                Some(point) => (point, false),
                None => return failed("No window is in front to scroll.").into(),
            },
        };
        let Some(pid) = app_for(point) else {
            return failed(match background::background_target() {
                Some(_) => {
                    "That spot is outside the window of the app Thingy works on in the background."
                }
                None => "No app's window is there to scroll.",
            })
            .into();
        };
        let window = window_of(pid, point);
        let hit = element_at(pid, point);
        bring_front(pid, hit.as_deref().and_then(window_of_element).as_deref());
        let marks = || scroll_marks(pid, point, hit.as_deref());
        let mode = background::mode();

        let probe = Probe::take(None, marks);
        post_to(pid, window, scroll_event(point, dx, dy));
        let posted = probe.changed(None, marks, SCROLL_CHECK, true).any();
        let fallback = match (posted, mode.background()) {
            (false, true) => background::fallback(mode, behind::covered(pid, point).as_deref()),
            _ => Fallback::Nothing,
        };

        if let Fallback::Refuse(refusal) = &fallback {
            log::info!("did not scroll in the background: {refusal:?}");
            let app = app_name(pid).unwrap_or_else(|| "the app".to_owned());
            let reply = failed(refusal.reason("scroll", &app));

            return match shown {
                true => landed(reply, point),
                false => reply.into(),
            };
        }

        if fallback == Fallback::BringForward {
            log::info!("a scroll in the background moved nothing; bringing app {pid} forward");
            come_front(pid, hit.as_deref().and_then(window_of_element).as_deref());
        }

        let reply = if posted {
            log::info!("scrolled with events posted to the app");
            done("Scrolled.")
        } else if hands::covers(&own_blockers(pid, point), point.x, point.y) {
            failed("Did not scroll: nothing there moved, and Thingy's own window covers the spot.")
        } else {
            let probe = Probe::take(None, marks);
            real_scroll(point, dx, dy);

            if probe.changed(None, marks, SCROLL_CHECK, true).any() {
                log::info!("scrolled with a real scroll, the pointer back after");
                done("Scrolled.")
            } else {
                log::info!("did not scroll: nothing under the point moved");
                failed(
                    "Did not scroll: nothing there moved, with events sent to the app or a real \
                     scroll. It may be at the end already, or not scrollable there.",
                )
            }
        };

        match shown {
            true => landed(reply, point),
            false => reply.into(),
        }
    }

    /// The element `target` names, once read again and found the same as
    /// when its table was read; else why not.
    fn element(&self, target: Target) -> Result<Element, String> {
        let (table, index) = match target {
            Target::Element { index } => (
                self.last
                    .ok_or("No elements were read yet; take a new tree.")?,
                index,
            ),
            Target::Ref { table, index } => (table, index),
            Target::Point { .. } => return Err("A point is not an element.".to_owned()),
        };
        let element = lock(&TABLES)
            .get(table, index)
            .cloned()
            .map_err(|stale| stale.to_string())?;
        tables::check(&element.seen, seen_now(&element.ax).as_ref())
            .map_err(|stale| format!("{stale} (element {index})"))?;
        Ok(element)
    }

    /// A target in screen points.
    fn point(&self, target: Target) -> Result<CGPoint, String> {
        match target {
            Target::Element { .. } | Target::Ref { .. } => self
                .element(target)?
                .center
                .ok_or_else(|| "That element has no place on screen.".to_owned()),
            // Screenshot pixels to global points: scaled by the points per pixel, from the
            // corner of the display it showed.
            Target::Point { x, y } => Ok(CGPoint::new(
                self.origin.x + x * self.scale,
                self.origin.y + y * self.scale,
            )),
        }
    }
}

pub fn permissions() -> Permissions {
    Permissions {
        screen_recording: CGPreflightScreenCaptureAccess(),
        // SAFETY: a plain query with no arguments.
        accessibility: unsafe { AXIsProcessTrusted() },
    }
}

/// Asks macOS for `permission` and opens its page in System Settings, where
/// the user turns Thingy on.
pub fn request(permission: Permission) {
    prompt(permission);
    let pane = match permission {
        Permission::ScreenRecording => "Privacy_ScreenCapture",
        Permission::Accessibility => "Privacy_Accessibility",
        Permission::Automation => "Privacy_Automation",
        Permission::ChromeJavaScript => {
            allow_chrome_javascript();
            return;
        }
    };
    open_pane(pane);
}

/// Opens `pane` of System Settings, Privacy & Security.
fn open_pane(pane: &str) {
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{pane}");

    if let Err(e) = Command::new("open").arg(url).status() {
        log::warn!("opening System Settings: {e}");
    }
}

/// Whether Thingy has Full Disk Access. macOS has no call that tells, so
/// this opens the user's privacy database, which only that access allows.
/// The try never prompts, and adds Thingy to the list in System Settings.
pub fn full_disk_allowed() -> bool {
    dirs::home_dir().is_some_and(|home| {
        File::open(home.join("Library/Application Support/com.apple.TCC/TCC.db")).is_ok()
    })
}

/// Opens the Full Disk Access page of System Settings, with Thingy listed.
pub fn allow_full_disk() {
    if !full_disk_allowed() {
        open_pane("Privacy_AllFiles");
    }
}

/// Asks macOS for `permission` with its own prompt, which also adds Thingy
/// to the permission's list in System Settings. macOS shows each prompt
/// only so often, whatever the app asks.
pub fn prompt(permission: Permission) {
    match permission {
        Permission::ScreenRecording => {
            if !CGRequestScreenCaptureAccess() {
                list_for_capture();
            }
        }
        Permission::Accessibility => {
            let prompt = CFDictionary::from_slices(
                // SAFETY: the key is a constant CFString the framework exports.
                &[unsafe { kAXTrustedCheckOptionPrompt }],
                &[CFBoolean::new(true)],
            );
            // SAFETY: the options dictionary maps the prompt key to a boolean.
            unsafe { AXIsProcessTrustedWithOptions(Some(prompt.as_opaque())) };
        }
        // macOS asks for Automation itself the first time Thingy sends Chrome
        // an Apple Event, and Chrome's switch is in Chrome.
        Permission::Automation | Permission::ChromeJavaScript => {}
    }
}

/// Opens Chrome and turns on its Allow JavaScript from Apple Events through
/// its menu; when that fails, as with Chrome's menus in another language,
/// leaves Chrome in front for the user to choose it.
fn allow_chrome_javascript() {
    if let Err(e) = Command::new("open").args(["-a", "Google Chrome"]).status() {
        log::warn!("opening Chrome: {e}");
        return;
    }

    // Chrome needs a moment to build its menus when it was not open.
    std::thread::sleep(std::time::Duration::from_secs(1));

    if let Err(e) = super::chrome::allow_javascript(&super::chrome::osascript) {
        log::info!("turning on Chrome's JavaScript from Apple Events: {e}");
    }
}

/// Asks ScreenCaptureKit for what it could capture, once, and drops the
/// answer: some versions of macOS list an app under Screen Recording only
/// after it used ScreenCaptureKit, not after the Core Graphics request.
fn list_for_capture() {
    let ignore = RcBlock::new(|_: *mut SCShareableContent, _: *mut NSError| {});
    // SAFETY: the handler is a valid block that outlives the call, as
    // ScreenCaptureKit copies it, and it touches neither argument.
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&ignore) };
}

fn trusted() -> Option<Reply> {
    (!permissions().accessibility).then(|| missing(Permission::Accessibility))
}

fn done(detail: impl Into<String>) -> Reply {
    Reply::Done {
        detail: detail.into(),
    }
}

fn failed(reason: impl Into<String>) -> Reply {
    Reply::Failed {
        reason: reason.into(),
        missing: None,
    }
}

fn missing(permission: Permission) -> Reply {
    Reply::Failed {
        reason: format!(
            "{} is not allowed for Thingy on this Mac.",
            permission.as_ref()
        ),
        missing: Some(permission),
    }
}

/// Rounds a length in points to whole pixels, at least one.
fn pixels(points: f64) -> usize {
    // Display sizes are a few thousand points, far inside usize.
    points.round().max(1.0) as usize
}

/// The display the frontmost app's window is on, else the main display.
pub(super) fn front_display() -> CGDirectDisplayID {
    let main = CGMainDisplayID();
    let Some(center) = front_window_center() else {
        return main;
    };
    let mut display: CGDirectDisplayID = 0;
    let mut count: u32 = 0;
    // SAFETY: both out pointers are valid, and room for one display is asked for.
    let error = unsafe { CGGetDisplaysWithPoint(center, 1, &mut display, &mut count) };

    match error == CGError::Success && count > 0 {
        true => display,
        false => main,
    }
}

/// The centre of the frontmost app's focused window, in global points.
fn front_window_center() -> Option<CGPoint> {
    focused_window_center().or_else(listed_window_center)
}

/// The centre of the frontmost window that is not Thingy's, by the window
/// list, which needs no Accessibility.
fn listed_window_center() -> Option<CGPoint> {
    let window = listed_windows(true)
        .into_iter()
        .find(|window| !own_pid(window.pid))?;
    Some(CGPoint::new(
        f64::from(window.x) + f64::from(window.width) / 2.0,
        f64::from(window.y) + f64::from(window.height) / 2.0,
    ))
}

fn focused_window_center() -> Option<CGPoint> {
    let (app, _) = front_app()?;
    let window = attr(&app, "AXFocusedWindow")
        .and_then(as_element)
        .or_else(|| children(&app, "AXWindows").into_iter().next())?;
    let (origin, size) = frame(&window)?;
    Some(CGPoint::new(
        origin.x + size.width / 2.0,
        origin.y + size.height / 2.0,
    ))
}

/// Display `display_id` at `width` by `height` pixels, with the pointer,
/// without Thingy's own windows or the apps the privacy shield blocks.
fn capture(
    display_id: CGDirectDisplayID,
    width: usize,
    height: usize,
) -> Result<SentImage, String> {
    capture_with(
        Source::Display(display_id),
        width,
        height,
        is_hidden,
        true,
        |image| Ok(SentImage(image.retain())),
    )
}

/// What becomes of a picture whose text could not be checked for secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unread {
    Send,
    Refuse,
}

/// Whether Thingy may read the screen, asking macOS the first time.
pub(super) fn may_record_screen() -> bool {
    CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess()
}

/// `image`, a picture of `display`, as a JPEG with the privacy shield's
/// masks painted on: password fields of the app in front, and text that
/// reads as a secret.
fn masked_jpeg(image: &CGImage, display: Points, unread: Unread) -> Result<Vec<u8>, String> {
    if !privacy::on() {
        return jpeg(image, &[]);
    }

    let size = (
        CGImage::width(Some(image)) as f64,
        CGImage::height(Some(image)) as f64,
    );
    let started = Instant::now();
    let mut masks = privacy::field_masks(&private_fields(), display, size);
    let fields = masks.len();

    match read_text(image) {
        Ok(lines) => masks.extend(privacy::text_masks(&lines, size)),
        Err(reason) if unread == Unread::Refuse => {
            return Err(format!("its text could not be checked: {reason}"));
        }
        Err(reason) => log::warn!("reading a screenshot's text for secrets: {reason}"),
    }

    if !masks.is_empty() {
        log::info!(
            "privacy shield masked {fields} fields and {} lines in {} ms",
            masks.len() - fields,
            started.elapsed().as_millis()
        );
    }

    jpeg(image, &masks)
}

/// Where the password fields of the app in front are, in global points:
/// secure text fields, and text fields named for a password, a code or a
/// key. Searches its focused window for a little while, and always takes
/// the focused element, which may lie deep in a web page.
fn private_fields() -> Vec<Points> {
    if trusted().is_some() {
        return Vec::new();
    }

    let Some((app, _)) = front_app() else {
        return Vec::new();
    };

    // A blocked app's windows are left out of the picture, and it is not read.
    if element_pid(&app).and_then(blocked_app).is_some() {
        return Vec::new();
    }

    let mut found = Vec::new();
    let mut add = |element: &AXUIElement| {
        let role = string_attr(element, "AXRole").unwrap_or_default();

        if !matches!(
            role.as_str(),
            "AXTextField" | "AXTextArea" | "AXSecureTextField"
        ) {
            return;
        }

        let subrole = string_attr(element, "AXSubrole");
        let name = ["AXTitle", "AXDescription", "AXPlaceholderValue"]
            .into_iter()
            .filter_map(|name| string_attr(element, name))
            .collect::<Vec<_>>()
            .join(" ");

        if privacy::private_field(&role, subrole.as_deref(), &name)
            && let Some(frame) = frame(element)
        {
            found.push(Points {
                x: frame.0.x,
                y: frame.0.y,
                width: frame.1.width,
                height: frame.1.height,
            });
        }
    };

    if let Some(focused) = attr(&app, "AXFocusedUIElement").and_then(as_element) {
        add(&focused);
    }

    let until = Instant::now() + PRIVATE_FIELD_TIME;
    let mut queue: std::collections::VecDeque<_> = attr(&app, "AXFocusedWindow")
        .and_then(as_element)
        .into_iter()
        .collect();
    let mut left = PRIVATE_FIELD_NODES;

    while let Some(node) = queue.pop_front() {
        if left == 0 || Instant::now() >= until {
            break;
        }

        left -= 1;
        add(&node);
        queue.extend(children(&node, "AXChildren"));
    }

    found
}

/// The lines of text on `image`, read by Vision on this Mac.
fn read_text(image: &CGImage) -> Result<Vec<ReadLine>, String> {
    let request = VNRecognizeTextRequest::new();
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Fast);
    request.setUsesLanguageCorrection(false);
    // SAFETY: the image is live, and an empty dictionary is valid options.
    let handler = unsafe {
        VNImageRequestHandler::initWithCGImage_options(
            VNImageRequestHandler::alloc(),
            image,
            &NSDictionary::new(),
        )
    };
    let requests: Retained<NSArray<VNRequest>> =
        NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(
            request.clone(),
        ))]);
    handler
        .performRequests_error(&requests)
        .map_err(|error| error.localizedDescription().to_string())?;

    let lines = request
        .results()
        .map(|results| {
            results
                .iter()
                .filter_map(|observation| {
                    let text = observation.topCandidates(1).firstObject()?.string();
                    // SAFETY: a plain getter on a live observation.
                    let bounds = unsafe { observation.boundingBox() };
                    Some(ReadLine {
                        text: text.to_string(),
                        x: bounds.origin.x,
                        y: bounds.origin.y,
                        width: bounds.size.width,
                        height: bounds.size.height,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(lines)
}

/// A picture of the front display for live mode's stream, without
/// Thingy's own windows, such as live mode's animated capsule, and without
/// the pointer, which is the user's. At most `max_side` pixels on its longer
/// side.
pub(super) fn frame_shot(max_side: u32) -> Result<Shot, String> {
    if !CGPreflightScreenCaptureAccess() {
        return Err("Screen Recording is not allowed.".to_owned());
    }

    // In the background, the target's window, wherever it is.
    if let Some(pid) = background::background_target() {
        return behind::window_shot(pid, max_side, false);
    }

    let display = front_display();
    let bounds = CGDisplayBounds(display);
    let longest = bounds.size.width.max(bounds.size.height);

    if longest <= 0.0 {
        return Err("The display has no size.".to_owned());
    }

    let factor = (f64::from(max_side) / longest).min(1.0);
    let (width, height) = (
        pixels(bounds.size.width * factor),
        pixels(bounds.size.height * factor),
    );
    let image = capture_with(
        Source::Display(display),
        width,
        height,
        is_hidden,
        false,
        |image| Ok(SentImage(image.retain())),
    )?;
    Ok(Shot {
        image,
        display: Display {
            x: bounds.origin.x,
            y: bounds.origin.y,
            width: bounds.size.width,
            height: bounds.size.height,
        },
    })
}

/// A picture `frame_shot` took.
pub(super) struct Shot {
    image: SentImage,
    pub(super) display: Display,
}

/// A captured image, handed from ScreenCaptureKit's queue to the watcher.
struct SentImage(CFRetained<CGImage>);

// SAFETY: a CGImage is immutable once made, and Core Graphics allows using
// one from any thread.
unsafe impl Send for SentImage {}

impl Shot {
    /// Its pixels as a luma grid of `grid` samples, for telling pictures apart.
    pub(super) fn grid(&self, grid: (usize, usize)) -> Result<Vec<u8>, String> {
        let image = Some(&*self.image.0);

        if CGImage::bits_per_pixel(image) != 32 {
            return Err("The frame is not 32 bits a pixel.".to_owned());
        }

        let data = CGImage::data_provider(image)
            .and_then(|provider| CGDataProvider::data(Some(&provider)))
            .ok_or("The frame has no pixels.")?;
        Ok(super::watch::sample(
            &data.to_vec(),
            CGImage::width(image),
            CGImage::height(image),
            CGImage::bytes_per_row(image),
            grid,
        ))
    }

    /// The picture as a JPEG for the stream, with its size in pixels.
    pub(super) fn frame(&self, seq: u64) -> Result<Picture, String> {
        let image = &*self.image.0;
        Ok(Picture {
            seq,
            jpeg: masked_jpeg(image, self.points(), Unread::Send)?,
            width: u32::try_from(CGImage::width(Some(image))).unwrap_or(u32::MAX),
            height: u32::try_from(CGImage::height(Some(image))).unwrap_or(u32::MAX),
            display: self.display,
        })
    }

    /// The picture as a JPEG with the privacy shield's masks. Fails when its
    /// text could not be checked for secrets.
    pub(super) fn private_jpeg(&self) -> Result<Vec<u8>, String> {
        masked_jpeg(&self.image.0, self.points(), Unread::Refuse)
    }

    fn points(&self) -> Points {
        Points {
            x: self.display.x,
            y: self.display.y,
            width: self.display.width,
            height: self.display.height,
        }
    }
}

/// What a picture shows.
#[derive(Debug, Clone, Copy)]
enum Source {
    /// A whole display, by its id.
    Display(CGDirectDisplayID),
    /// One window, by its number, whether in front or not.
    Window(u32),
}

/// `source` at `width` by `height` pixels without the windows `exclude`
/// picks, with the pointer when `cursor`, made into a `T` by `make`. A
/// window `exclude` picks is not captured at all.
fn capture_with<T: Send + 'static>(
    source: Source,
    width: usize,
    height: usize,
    exclude: fn(&SCWindow) -> bool,
    cursor: bool,
    make: fn(&CGImage) -> Result<T, String>,
) -> Result<T, String> {
    let (tx, rx) = sync_channel::<Result<T, String>>(1);
    let on_content = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            let started = (|| {
                // SAFETY: ScreenCaptureKit passes live content, or null with
                // an error, for the length of the call.
                let content = unsafe { content.as_ref() }.ok_or_else(|| error_text(error))?;
                // SAFETY: plain getters on live objects.
                let displays = unsafe { content.displays() };
                let display_id = match source {
                    Source::Display(id) => id,
                    Source::Window(_) => 0,
                };
                let display = displays
                    .iter()
                    .find(|display| unsafe { display.displayID() } == display_id)
                    .or_else(|| displays.firstObject())
                    .ok_or("This Mac has no display to capture.")?;
                // One window alone, behind others or not: none of Thingy's
                // and none the privacy shield blocks can be it.
                let window = match source {
                    Source::Display(_) => None,
                    // SAFETY: plain getters on the live content and its windows.
                    Source::Window(number) => Some(
                        unsafe { content.windows() }
                            .iter()
                            .find(|window| unsafe { window.windowID() } == number)
                            .ok_or("That window is no longer on screen.")?,
                    ),
                };

                if window.as_ref().is_some_and(|window| exclude(window)) {
                    return Err("The privacy shield keeps that window out of pictures.".to_owned());
                }

                // SAFETY: the display came from the content just read, and
                // the configuration only takes plain values.
                // The overlay that shows the assistant at work is not
                // part of what it looks at.
                // SAFETY: a plain getter on the live content.
                let overlay = unsafe { content.windows() }
                    .iter()
                    .filter(|window| exclude(window))
                    .collect::<Vec<_>>();
                let overlay = NSArray::from_retained_slice(&overlay);
                let (filter, config) = unsafe {
                    let filter = match &window {
                        Some(window) => SCContentFilter::initWithDesktopIndependentWindow(
                            SCContentFilter::alloc(),
                            window,
                        ),
                        None => SCContentFilter::initWithDisplay_excludingWindows(
                            SCContentFilter::alloc(),
                            &display,
                            &overlay,
                        ),
                    };
                    let config = SCStreamConfiguration::new();
                    config.setWidth(width);
                    config.setHeight(height);
                    config.setShowsCursor(cursor);
                    (filter, config)
                };
                let tx = tx.clone();
                let on_image = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
                    // SAFETY: the image is live, or null with an error, for
                    // the length of the call.
                    let result = match unsafe { image.as_ref() } {
                        Some(image) => make(image),
                        None => Err(error_text(error)),
                    };
                    // The waiter may have given up already; then nobody
                    // wants the image.
                    let _ = tx.try_send(result);
                });
                // SAFETY: the filter and configuration are live, and the
                // handler only sends on a channel.
                unsafe {
                    SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
                        &filter,
                        &config,
                        Some(&on_image),
                    );
                }
                Ok::<(), String>(())
            })();

            if let Err(reason) = started {
                // As above: a waiter that timed out no longer listens.
                let _ = tx.try_send(Err(reason));
            }
        },
    );
    // SAFETY: the handler is a valid block that outlives the call, as
    // ScreenCaptureKit copies it.
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&on_content) };
    rx.recv_timeout(CAPTURE_TIMEOUT)
        .map_err(|_| "The screenshot took too long.".to_owned())?
}

/// Whether `window` is one of Thingy's own.
fn is_own_window(window: &SCWindow) -> bool {
    let own = i32::try_from(std::process::id()).unwrap_or(-1);
    // SAFETY: plain getters on a live window and its live application.
    unsafe { window.owningApplication() }.is_some_and(|app| unsafe { app.processID() } == own)
}

/// Whether `window` stays out of what the assistant sees: one of Thingy's
/// own, such as the avatar, the bar or the overlay, or a window of an app
/// the privacy shield blocks.
fn is_hidden(window: &SCWindow) -> bool {
    // SAFETY: plain getters on a live window and its live application.
    is_own_window(window)
        || unsafe { window.owningApplication() }.is_some_and(|app| {
            let (name, bundle) = unsafe { (app.applicationName(), app.bundleIdentifier()) };
            privacy::blocked(&name.to_string(), &bundle.to_string())
        })
}

fn error_text(error: *mut NSError) -> String {
    // SAFETY: the framework passes a live error or null.
    match unsafe { error.as_ref() } {
        Some(error) => format!("The screenshot failed: {}", error.localizedDescription()),
        None => "The screenshot failed.".into(),
    }
}

/// `image` as a JPEG, with `masks` painted black. Fails rather than send
/// a picture whose masks could not be painted.
fn jpeg(image: &CGImage, masks: &[Mask]) -> Result<Vec<u8>, String> {
    let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), image);

    if !masks.is_empty() {
        paint(&rep, masks)?;
    }

    let quality = NSNumber::new_f64(QUALITY);
    let value: &AnyObject = &quality;
    // SAFETY: the key is a constant NSString AppKit exports.
    let key = unsafe { NSImageCompressionFactor };
    let properties = NSDictionary::from_slices(&[key], &[value]);
    // SAFETY: the properties map the compression key to a number, as the
    // JPEG encoder expects.
    let data =
        unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::JPEG, &properties) }
            .ok_or("The screenshot could not be encoded.")?;
    Ok(data.to_vec())
}

/// Paints `masks` into `rep`'s own pixels, which it encodes from.
fn paint(rep: &NSBitmapImageRep, masks: &[Mask]) -> Result<(), String> {
    let format = rep.bitmapFormat();
    let bits = usize::try_from(rep.bitsPerSample()).unwrap_or(0);

    if rep.isPlanar()
        || format.contains(NSBitmapFormat::FloatingPointSamples)
        || !matches!(bits, 8 | 16)
    {
        return Err("The screenshot's pixels cannot be masked.".to_owned());
    }

    let samples = usize::try_from(rep.samplesPerPixel()).unwrap_or(0);
    let alpha = rep
        .hasAlpha()
        .then(|| match format.contains(NSBitmapFormat::AlphaFirst) {
            true => 0,
            false => samples.saturating_sub(1),
        });
    let layout = Layout {
        width: usize::try_from(rep.pixelsWide()).unwrap_or(0),
        height: usize::try_from(rep.pixelsHigh()).unwrap_or(0),
        bytes_per_row: usize::try_from(rep.bytesPerRow()).unwrap_or(0),
        samples,
        bytes_per_sample: bits / 8,
        alpha,
    };
    let data = rep.bitmapData();

    if data.is_null() {
        return Err("The screenshot has no pixels to mask.".to_owned());
    }

    // SAFETY: a meshed bitmap's data is `bytesPerRow` times `pixelsHigh`
    // bytes, owned by `rep`, which outlives this borrow and is not read
    // meanwhile.
    let pixels =
        unsafe { std::slice::from_raw_parts_mut(data, layout.bytes_per_row * layout.height) };
    privacy::paint(pixels, layout, masks)
}

/// The value of `name` on `element`, when it has one.
pub(super) fn attr(element: &AXUIElement, name: &str) -> Option<CFRetained<CFType>> {
    // Thingy's own elements are never read here; see `own_pid`.
    if is_own(element) {
        return None;
    }

    let name = CFString::from_str(name);
    let mut value: *const CFType = ptr::null();
    // SAFETY: `value` is a valid out pointer; on success it holds a +1
    // reference we take over.
    let error = unsafe { element.copy_attribute_value(&name, NonNull::from(&mut value)) };

    if error != AXError::Success {
        return None;
    }

    let value = NonNull::new(value.cast_mut())?;
    // SAFETY: the copy returned an owned reference, released on drop.
    Some(unsafe { CFRetained::from_raw(value) })
}

pub(super) fn as_element(value: CFRetained<CFType>) -> Option<CFRetained<AXUIElement>> {
    value.downcast::<AXUIElement>().ok()
}

pub(super) fn string_attr(element: &AXUIElement, name: &str) -> Option<String> {
    let value = attr(element, name)?;

    if let Some(text) = value.downcast_ref::<CFString>() {
        return Some(text.to_string());
    }

    if let Some(number) = value.downcast_ref::<CFNumber>() {
        return number.as_f64().map(|n| n.to_string());
    }

    None
}

pub(super) fn bool_attr(element: &AXUIElement, name: &str) -> Option<bool> {
    attr(element, name)?
        .downcast_ref::<CFBoolean>()
        .map(CFBoolean::as_bool)
}

pub(super) fn children(element: &AXUIElement, name: &str) -> Vec<CFRetained<AXUIElement>> {
    let Some(value) = attr(element, name) else {
        return Vec::new();
    };
    let Some(array) = value.downcast_ref::<CFArray>() else {
        return Vec::new();
    };
    // SAFETY: an accessibility array holds CF objects; each is checked
    // before use.
    let array = unsafe { array.cast_unchecked::<CFType>() };
    array.iter().filter_map(as_element).collect()
}

pub(super) fn frame(element: &AXUIElement) -> Option<(CGPoint, CGSize)> {
    let position = attr(element, "AXPosition")?.downcast::<AXValue>().ok()?;
    let size = attr(element, "AXSize")?.downcast::<AXValue>().ok()?;
    let mut point = CGPoint::new(0.0, 0.0);
    let mut extent = CGSize::new(0.0, 0.0);
    // SAFETY: each out pointer matches the type asked for.
    let read = unsafe {
        position.value(AXValueType::CGPoint, NonNull::from(&mut point).cast())
            && size.value(AXValueType::CGSize, NonNull::from(&mut extent).cast())
    };
    read.then_some((point, extent))
}

/// How many parents up a web page's element may sit below its web area.
const WEB_DEPTH: usize = 40;

/// Whether `element` is inside a web page, below an `AXWebArea`.
fn in_web_page(element: &AXUIElement) -> bool {
    let mut node = attr(element, "AXParent").and_then(as_element);

    for _ in 0..WEB_DEPTH {
        let Some(each) = node else {
            return false;
        };

        if string_attr(&each, "AXRole").as_deref() == Some("AXWebArea") {
            return true;
        }

        node = attr(&each, "AXParent").and_then(as_element);
    }

    false
}

fn pressable(element: &AXUIElement) -> bool {
    has_action(element, "AXPress")
}

/// Whether `element` lists the accessibility action `action`.
fn has_action(element: &AXUIElement, action: &str) -> bool {
    let mut names: *const CFArray = ptr::null();
    // SAFETY: `names` is a valid out pointer; on success it holds a +1 array.
    let error = unsafe { element.copy_action_names(NonNull::from(&mut names)) };
    let Some(names) = NonNull::new(names.cast_mut()).filter(|_| error == AXError::Success) else {
        return false;
    };
    // SAFETY: the copy returned an owned array of action name strings.
    let names = unsafe { CFRetained::from_raw(names) };
    let names = unsafe { names.cast_unchecked::<CFType>() };
    names.iter().any(|name| {
        name.downcast_ref::<CFString>()
            .is_some_and(|name| name.to_string() == action)
    })
}

/// Reads `ax` and its children, spending one of `budget` on each.
fn read(ax: CFRetained<AXUIElement>, depth: usize, budget: &mut usize) -> Node<Element> {
    *budget = budget.saturating_sub(1);
    let frame = frame(&ax);
    let role = string_attr(&ax, "AXRole").unwrap_or_default();
    // A web page's password field is a text field with a secure subrole.
    let subrole = (role == "AXTextField")
        .then(|| string_attr(&ax, "AXSubrole"))
        .flatten();
    let title = string_attr(&ax, "AXTitle");
    let description = string_attr(&ax, "AXDescription");
    let value = string_attr(&ax, "AXValue");
    let pressable = pressable(&ax);
    let kids = if depth < MAX_DEPTH && *budget > 0 {
        children(&ax, "AXChildren")
    } else {
        Vec::new()
    };
    let mut nodes = Vec::with_capacity(kids.len());

    for kid in kids {
        if *budget == 0 {
            break;
        }

        nodes.push(read(kid, depth + 1, budget));
    }

    let label = [&title, &description, &value]
        .into_iter()
        .flatten()
        .find(|text| !text.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| role.trim_start_matches("AX").to_owned());
    let enabled = bool_attr(&ax, "AXEnabled").unwrap_or(true);
    let center = frame.map(|(origin, size)| {
        CGPoint::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0)
    });
    let seen = Seen {
        role: role.clone(),
        name: tree::name(&role, [&title, &description, &value]).unwrap_or_default(),
        frame: frame.map(as_frame),
        enabled,
    };
    Node {
        enabled,
        focused: bool_attr(&ax, "AXFocused").unwrap_or(false),
        visible: frame.is_some_and(|(_, size)| size.width > 0.0 && size.height > 0.0),
        pressable,
        frame: frame.map(as_frame),
        handle: Element {
            center,
            label: format!("{:?}", privacy::shown(&label)),
            seen,
            ax,
        },
        role,
        subrole,
        title,
        description,
        value,
        children: nodes,
    }
}

fn as_rect((origin, size): (CGPoint, CGSize)) -> Rect {
    Rect {
        x: origin.x,
        y: origin.y,
        width: size.width,
        height: size.height,
    }
}

fn as_frame((origin, size): (CGPoint, CGSize)) -> Frame {
    Frame {
        x: origin.x,
        y: origin.y,
        width: size.width,
        height: size.height,
    }
}

/// How `ax` looks now, or `None` when it is gone.
fn seen_now(ax: &AXUIElement) -> Option<Seen> {
    let role = string_attr(ax, "AXRole")?;
    let title = string_attr(ax, "AXTitle");
    let description = string_attr(ax, "AXDescription");
    let value = string_attr(ax, "AXValue");
    Some(Seen {
        name: tree::name(&role, [&title, &description, &value]).unwrap_or_default(),
        frame: frame(ax).map(as_frame),
        enabled: bool_attr(ax, "AXEnabled").unwrap_or(true),
        role,
    })
}

/// The app the assistant works on: a background task's target, else the
/// frontmost one, or when that is Thingy itself, the one whose window is
/// frontmost behind it. Never Thingy, whose own tree must not be read here.
pub(super) fn front_app() -> Option<(CFRetained<AXUIElement>, Option<String>)> {
    if let Some(pid) = background::background_target().filter(|pid| !own_pid(*pid)) {
        let running = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .filter(|app| !app.isTerminated());

        if let Some(running) = running {
            // SAFETY: making an element for a pid has no preconditions.
            let app = unsafe { AXUIElement::new_application(pid) };
            // SAFETY: `app` is a live element; the timeout covers its children.
            unsafe { app.set_messaging_timeout(AX_TIMEOUT) };
            return Some((app, running.localizedName().map(|name| name.to_string())));
        }
    }

    in_front()
}

/// The app in front, or behind Thingy when Thingy is in front.
fn in_front() -> Option<(CFRetained<AXUIElement>, Option<String>)> {
    let front = NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| {
            (
                app.processIdentifier(),
                app.localizedName().map(|name| name.to_string()),
            )
        });
    let behind: Vec<i32> = listed_windows(true).iter().map(|w| w.pid).collect();
    let own = i32::try_from(std::process::id()).unwrap_or(-1);
    let pid = super::hands::working_pid(front.as_ref().map(|(pid, _)| *pid), &behind, own)?;
    let name = front
        .filter(|(front, _)| *front == pid)
        .and_then(|(_, name)| name);
    // SAFETY: making an element for a pid has no preconditions.
    let app = unsafe { AXUIElement::new_application(pid) };
    // SAFETY: `app` is a live element; the timeout covers its children.
    unsafe { app.set_messaging_timeout(AX_TIMEOUT) };
    Some((app, name))
}

/// Reads the app the assistant works on as a new table.
fn read_screen(max_elements: u32) -> Result<Tree, Box<Reply>> {
    read_screen_unless(max_elements, None)
}

/// Reads the app the assistant works on as a new table, unless it lists
/// the same as `last`, which then comes back as it was, on its table.
pub(super) fn read_screen_unless(
    max_elements: u32,
    last: Option<&Tree>,
) -> Result<Tree, Box<Reply>> {
    if let Some(no) = trusted() {
        return Err(Box::new(no));
    }

    let Some((app, front_name)) = front_app() else {
        return Err(Box::new(failed("No app is in front.")));
    };

    if let Some(pid) = element_pid(&app)
        && let Some(name) = blocked_app(pid)
    {
        return Err(Box::new(failed(format!(
            "{name} is private: the privacy shield keeps Thingy from reading it."
        ))));
    }

    if let Some(pid) = element_pid(&app) {
        let asked = {
            let mut asked = lock(&WEB_ASKED);
            let first = !asked.contains(&pid);
            if first {
                asked.push(pid);
            }
            first
        };

        if asked && web_content(&app) {
            // The app builds the page's tree once asked; give it a moment.
            sleep(WEB_TREE_WAIT);
        }
    }

    let app_name = string_attr(&app, "AXTitle")
        .filter(|name| !name.is_empty())
        .or(front_name)
        .unwrap_or_default();
    let window = attr(&app, "AXFocusedWindow")
        .and_then(as_element)
        .or_else(|| children(&app, "AXWindows").into_iter().next());
    let title = window.as_ref().and_then(|w| string_attr(w, "AXTitle"));
    let root = window.unwrap_or_else(|| app.clone());
    let mut budget = MAX_READ;
    let node = read(root, 0, &mut budget);
    let compact = tree::compact(node, usize::try_from(max_elements).unwrap_or(usize::MAX));
    let window = title
        .filter(|t| !t.is_empty())
        .map(|t| privacy::shown(&t).into_owned());

    if let Some(last) = last
        && last.table.is_some()
        && last.app == app_name
        && last.window == window
        && last.text == compact.text
    {
        return Ok(last.clone());
    }

    let elements = u32::try_from(compact.handles.len()).unwrap_or(u32::MAX);
    let table = lock(&TABLES).add(compact.handles);
    Ok(Tree {
        app: app_name,
        window,
        text: compact.text,
        elements,
        truncated: compact.truncated || budget == 0,
        table: Some(table),
    })
}

/// The screen as a spoken message carries it: the last one read while a
/// glance finds nothing changed since, else a new read. `None` when it
/// cannot be read.
pub fn screen(max_elements: u32) -> Option<Tree> {
    let glance = glance(None);

    if let Some(cached) = lock(&CACHED).as_ref()
        && cached.glance == glance
        && cached.at.elapsed() < CACHE_FOR
        && cached.tree.elements <= max_elements
    {
        return Some(cached.tree.clone());
    }

    let started = Instant::now();
    let tree = read_screen(max_elements).ok()?;
    log::info!(
        "read the screen for live mode: {} elements in {} ms",
        tree.elements,
        started.elapsed().as_millis()
    );
    *lock(&CACHED) = Some(Cached {
        glance,
        at: Instant::now(),
        tree: tree.clone(),
    });
    Some(tree)
}

/// Waits up to `wait` for what the frontmost app shows to differ from
/// `before`, then for it to hold still for a glance; says whether it
/// changed. A change that leaves no window in front yet, as an app that is
/// opening, waits on.
fn settle(before: u64, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    let mut changed = false;
    let mut last = before;

    loop {
        sleep(GLANCE_EVERY);
        let now = glance(None);
        let windowed = front_window_center().is_some();

        if changed && now == last && windowed {
            return true;
        }

        if now != before {
            changed = true;
        }

        last = now;

        if Instant::now() >= until {
            return changed;
        }
    }
}

/// Posts a key event to the app in front, marked as Thingy's own.
fn post(event: Option<CFRetained<CGEvent>>) {
    super::presses::posting_press();
    mark(event.as_deref());
    CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
    sleep(EVENT_GAP);
}

/// Posts a mouse event to process `pid` alone, as if the pointer were over
/// its window `window`: the system's pointer stays where the user left it.
/// Without the window's number the app could not tell which window it is
/// for, and Chrome and other web views would drop it.
fn post_to(pid: i32, window: Option<i64>, event: Option<CFRetained<CGEvent>>) {
    let event = event.as_deref();

    if let Some(window) = window {
        CGEvent::set_integer_value_field(
            event,
            CGEventField::MouseEventWindowUnderMousePointer,
            window,
        );
        CGEvent::set_integer_value_field(
            event,
            CGEventField::MouseEventWindowUnderMousePointerThatCanHandleThisEvent,
            window,
        );
    }

    super::presses::posting_press();
    mark(event);
    CGEvent::post_to_pid(pid, event);
    sleep(EVENT_GAP);
}

/// Marks `event` as one Thingy posted.
fn mark(event: Option<&CGEvent>) {
    CGEvent::set_integer_value_field(event, CGEventField::EventSourceUserData, OWN_EVENT);
}

/// How pressing an element went.
enum Pressed {
    /// It pressed, and the screen changed.
    Changed,
    /// It is a text field, now focused.
    Focused,
    /// It pressed, and nothing changed.
    Unchanged,
    /// Neither it nor its near parents could be pressed or focused.
    Refused,
}

/// Presses `element` through accessibility, or the nearest of its first
/// `parents` parents that presses, or focuses it when it is a text field.
fn press(element: &AXUIElement, parents: usize) -> Pressed {
    if is_own(element) {
        return Pressed::Refused;
    }

    if focus_field(element) {
        return Pressed::Focused;
    }

    let mut node = Some(element.retain());
    let hit = frame(element).map(as_rect);

    for climbed in 0..=parents {
        let Some(each) = node else {
            break;
        };

        // A parent much larger than what was hit, such as a whole post,
        // would be pressed at its centre: the click stays on what was hit.
        if climbed > 0 && !hands::may_press_parent(hit, frame(&each).map(as_rect)) {
            return Pressed::Refused;
        }

        if pressable(&each) {
            let marks = || click_marks(Some(&each));
            let probe = Probe::take(Some(&each), marks);
            let action = CFString::from_static_str("AXPress");
            // SAFETY: the element and the action name are live CF objects.
            let ok = unsafe { each.perform_action(&action) } == AXError::Success;

            if !ok {
                return Pressed::Refused;
            }

            return match probe.changed(Some(&each), marks, PRESS_CHECK, true).any() {
                true => Pressed::Changed,
                false => Pressed::Unchanged,
            };
        }

        node = attr(&each, "AXParent").and_then(as_element);
    }

    Pressed::Refused
}

/// The deepest element of app `pid` at `point`, in global points.
fn element_at(pid: i32, point: CGPoint) -> Option<CFRetained<AXUIElement>> {
    if own_pid(pid) {
        return None;
    }

    // SAFETY: making an element for a pid has no preconditions.
    let app = unsafe { AXUIElement::new_application(pid) };
    // SAFETY: `app` is a live element.
    unsafe { app.set_messaging_timeout(AX_TIMEOUT) };
    let mut hit: *const AXUIElement = ptr::null();
    // Points are a few thousand at most, well inside f32.
    #[allow(clippy::cast_possible_truncation)]
    // SAFETY: `hit` is a valid out pointer; on success it holds a +1 element.
    let error = unsafe {
        app.copy_element_at_position(point.x as f32, point.y as f32, NonNull::from(&mut hit))
    };
    let hit = NonNull::new(hit.cast_mut()).filter(|_| error == AXError::Success)?;
    // SAFETY: the copy returned an owned reference, released on drop.
    Some(unsafe { CFRetained::from_raw(hit) })
}

/// A click at `point` posted to app `pid`'s window there: the pointer moves
/// over it, the button goes down and up `count` times, for that app alone.
fn post_click(pid: i32, point: CGPoint, button: MouseButton, count: u8) {
    let window = window_of(pid, point);
    post_to(
        pid,
        window,
        CGEvent::new_mouse_event(None, CGEventType::MouseMoved, point, CGMouseButton::Left),
    );
    each_click(point, button, count, |event| post_to(pid, window, event));
}

/// How a click that pressing did not settle went.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Clicked {
    /// Mouse events posted to the app alone changed the screen.
    Posted,
    /// A real click changed it, the pointer going back after.
    Real,
    /// Neither changed anything.
    Nothing,
    /// Nothing changed, and Thingy's own window is over the point, so no
    /// real click was made.
    Covered,
    /// The page in Chrome clicked it with its own script, in the background.
    Page,
    /// In the background, nothing that leaves the user their pointer did
    /// it, and the setting keeps the app from coming forward.
    Refused(background::Refusal),
}

impl Clicked {
    /// What the reply says about clicking `what`, which was `pressed`
    /// first with no change, and `posted` a click when it was not text in
    /// a web page, clicked for real first.
    fn detail(self, what: &str, pressed: bool, posted: bool) -> String {
        let tried = match (pressed, posted) {
            (true, true) => Some("pressing it and a click sent to the app"),
            (true, false) => Some("pressing it"),
            (false, true) => Some("a click sent to the app"),
            (false, false) => None,
        };

        match (self, tried) {
            (Self::Posted | Self::Covered, _) => format!("Clicked {what}."),
            (Self::Page, _) => format!("Clicked {what} through the page in Chrome."),
            (Self::Refused(refusal), _) => refusal.reason(&format!("click {what}"), "the app"),
            (Self::Real, Some(tried)) => format!(
                "Clicked {what} with a real click, as {tried} changed nothing; the pointer \
                 went back."
            ),
            (Self::Real, None) => {
                format!("Clicked {what} with a real click; the pointer went back.")
            }
            (Self::Nothing, Some(tried)) => {
                format!("Clicked {what}, but nothing changed: not by {tried}, nor by a real click.")
            }
            (Self::Nothing, None) => {
                format!("Clicked {what} with a real click, but nothing changed.")
            }
        }
    }
}

/// Clicks `point` in app `pid`, after pressing did not settle it, the ways
/// the task's mode allows. The foreground goes through `click_through`. The
/// background tries the page's own script for a page in Chrome and events
/// posted to the app, then refuses, or brings the app forward and clicks
/// as the foreground does when the setting allows it. `target` is what is
/// there and `area` its frame.
fn click_with(
    pid: i32,
    point: CGPoint,
    button: MouseButton,
    count: u8,
    target: Option<&AXUIElement>,
    area: Option<Rect>,
    real_first: bool,
) -> (Clicked, CGPoint) {
    let mode = background::mode();

    if !mode.background() {
        return click_through(pid, point, button, count, target, area, real_first);
    }

    let action = match (button, count) {
        (MouseButton::Left, 1) => Action::Press,
        _ => Action::Click,
    };
    let place = Place {
        chrome_page: target.is_some_and(in_web_page) && is_chrome(pid),
        page_text: real_first,
    };
    let marks = || click_marks(target);

    for route in background::routes(mode, action, place) {
        match route {
            // The caller pressed it already.
            Route::Accessibility | Route::Real => {}
            Route::Chrome => {
                if let Some(target) = target
                    && behind::click_page(target, point)
                {
                    log::info!("clicked through the page in Chrome, in the background");
                    return (Clicked::Page, point);
                }
            }
            Route::Posted => {
                let probe = Probe::take(target, marks);
                post_click(pid, point, button, count);

                if probe
                    .changed(target, marks, PRESS_CHECK, false)
                    .posted_landed()
                {
                    log::info!("clicked with events posted to the app, in the background");
                    return (Clicked::Posted, point);
                }
            }
        }
    }

    let covered = behind::covered(pid, point);

    match background::fallback(mode, covered.as_deref()) {
        Fallback::Nothing => (Clicked::Nothing, point),
        Fallback::BringForward => {
            log::info!("a click in the background changed nothing; bringing app {pid} forward");
            come_front(pid, target.and_then(window_of_element).as_deref());
            click_through(pid, point, button, count, target, area, real_first)
        }
        Fallback::Refuse(refusal) => {
            log::info!("a click in the background changed nothing: {refusal:?}");
            (Clicked::Refused(refusal), point)
        }
    }
}

/// Whether app `pid` is Google Chrome, whose pages its own script can use.
fn is_chrome(pid: i32) -> bool {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|app| app.bundleIdentifier())
        .is_some_and(|id| id.to_string() == "com.google.Chrome")
}

/// Clicks `point` in app `pid` with events posted to it alone, then, when
/// that changed nothing a click should change, with a real click; with
/// `real_first`, only the real click. `target` is what is there and `area`
/// its frame. When one of Thingy's windows that takes clicks is over
/// the point, the real click goes to a free point of `area` instead. Says
/// how it went and where it clicked last.
fn click_through(
    pid: i32,
    point: CGPoint,
    button: MouseButton,
    count: u8,
    target: Option<&AXUIElement>,
    area: Option<Rect>,
    real_first: bool,
) -> (Clicked, CGPoint) {
    let marks = || click_marks(target);

    if real_first {
        log::info!("text in a web page: a real click, not one posted to the app");
    } else {
        let probe = Probe::take(target, marks);
        post_click(pid, point, button, count);

        // The pointer moving over a page highlights what is under it, which
        // changes the glance and nothing a click changes.
        let change = probe.changed(target, marks, PRESS_CHECK, false);

        if change.posted_landed() {
            log::info!("clicked with events posted to the app");
            return (Clicked::Posted, point);
        }

        if change == Change::Glance {
            log::info!("a click posted to the app changed only the glance, as a hover does");
        }
    }

    let blockers = own_blockers(pid, point);
    let real = match hands::covers(&blockers, point.x, point.y) {
        false => point,
        true => match area.and_then(|area| hands::free_point(area, &blockers)) {
            Some((x, y)) => {
                log::info!(
                    "a click posted to the app changed nothing, and Thingy covers {:.0},{:.0}; \
                     clicking {x:.0},{y:.0} of the same element",
                    point.x,
                    point.y
                );
                CGPoint::new(x, y)
            }
            None => {
                log::info!(
                    "a click posted to the app changed nothing, and Thingy covers {:.0},{:.0} \
                     and the rest of the element",
                    point.x,
                    point.y
                );
                return (Clicked::Covered, point);
            }
        },
    };

    let probe = Probe::take(target, marks);
    click_back(real, button, count);

    if probe.changed(target, marks, PRESS_CHECK, true).any() {
        log::info!(
            "clicked with a real click at {:.0},{:.0}, the pointer back after",
            real.x,
            real.y
        );
        (Clicked::Real, real)
    } else {
        log::info!("a click changed nothing, posted to the app or real");
        (Clicked::Nothing, real)
    }
}

/// A real click at `point`, then the pointer goes back where it was.
fn click_back(point: CGPoint, button: MouseButton, count: u8) {
    let was = pointer_at();
    post(CGEvent::new_mouse_event(
        None,
        CGEventType::MouseMoved,
        point,
        CGMouseButton::Left,
    ));
    each_click(point, button, count, post);
    back(was);
}

/// A real scroll at `point`, then the pointer goes back where it was.
fn real_scroll(point: CGPoint, dx: i32, dy: i32) {
    let was = pointer_at();
    post(CGEvent::new_mouse_event(
        None,
        CGEventType::MouseMoved,
        point,
        CGMouseButton::Left,
    ));
    post(scroll_event(point, dx, dy));
    back(was);
}

/// Where the pointer is now.
fn pointer_at() -> Option<CGPoint> {
    CGEvent::new(None).map(|event| CGEvent::location(Some(&event)))
}

/// Puts the pointer back at `was` without a mouse event: the app saw the
/// click or scroll where it was meant, and the user finds the pointer
/// where they left it.
fn back(was: Option<CGPoint>) {
    if let Some(was) = was {
        let _ = CGWarpMouseCursorPosition(was);
    }
}

/// A scroll of `dy` lines down and `dx` right at `point`.
fn scroll_event(point: CGPoint, dx: i32, dy: i32) -> Option<CFRetained<CGEvent>> {
    // A positive wheel moves the content down, which is scrolling up.
    let event = CGEvent::new_scroll_wheel_event2(
        None,
        CGScrollEventUnit::Line,
        2,
        -dy.clamp(-100, 100),
        -dx.clamp(-100, 100),
        0,
    );
    CGEvent::set_location(event.as_deref(), point);
    event
}

/// Thingy's own windows that would take a real click at `point` meant
/// for app `pid`: those in front of its window there that take clicks,
/// such as the strip with Stop or live mode's avatar. The overlay's ring
/// lets clicks through, and a window behind the app's takes nothing.
fn own_blockers(pid: i32, point: CGPoint) -> Vec<AppWindow> {
    let own = i32::try_from(std::process::id()).unwrap_or(-1);
    let mut display: CGDirectDisplayID = 0;
    let mut count: u32 = 0;
    // SAFETY: both out pointers are valid, and room for one display is asked for.
    let error = unsafe { CGGetDisplaysWithPoint(point, 1, &mut display, &mut count) };
    let screen = (error == CGError::Success && count > 0).then(|| {
        let b = CGDisplayBounds(display);
        Rect {
            x: b.origin.x,
            y: b.origin.y,
            width: b.size.width,
            height: b.size.height,
        }
    });
    let blockers = hands::blockers(
        &windows_with_numbers(false),
        own,
        window_of(pid, point),
        &hands::click_through(),
        screen,
    );

    for window in blockers.iter().filter(|w| w.frame.holds(point.x, point.y)) {
        log::info!(
            "Thingy's window {} at {:.0},{:.0} {:.0}x{:.0} points is over {:.0},{:.0}",
            window.number,
            window.frame.x,
            window.frame.y,
            window.frame.width,
            window.frame.height,
            point.x,
            point.y
        );
    }

    blockers
}

/// The screen before an action, to tell whether the action changed it:
/// `marks`, a fingerprint of what the action should change, and the wider
/// `glance` of the front window, which counts only when it held still on
/// its own before, as a page with a ticking clock or a playing video never
/// does.
struct Probe {
    marks: u64,
    glance: u64,
    steady: bool,
}

impl Probe {
    fn take(also: Option<&AXUIElement>, marks: impl Fn() -> u64) -> Self {
        let first = glance(also);
        sleep(GLANCE_EVERY);
        let glance = glance(also);
        Self {
            marks: marks(),
            glance,
            steady: first == glance,
        }
    }

    /// What changed on the screen within `wait`. A change of `marks`
    /// ends the wait at once, and so does one of the glance when
    /// `glance_ends`; else the wait goes on in case the marks change.
    fn changed(
        &self,
        also: Option<&AXUIElement>,
        marks: impl Fn() -> u64,
        wait: Duration,
        glance_ends: bool,
    ) -> Change {
        let until = Instant::now() + wait;
        let mut seen = Change::Nothing;

        loop {
            sleep(GLANCE_EVERY);

            if marks() != self.marks {
                return Change::Marks;
            }

            if self.steady && seen == Change::Nothing && glance(also) != self.glance {
                seen = Change::Glance;

                if glance_ends {
                    return seen;
                }
            }

            if Instant::now() >= until {
                return seen;
            }
        }
    }
}

/// What a click on `target` changes: the app in front, its window's title,
/// its windows and menus, what has focus, and `target` itself with what it
/// holds, such as a Like button's name turning to Liked. Frames are left
/// out, so a page moving on its own does not count.
fn click_marks(target: Option<&AXUIElement>) -> u64 {
    let mut hash = DefaultHasher::new();
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier())
        .hash(&mut hash);

    if let Some((app, _)) = front_app() {
        children(&app, "AXChildren").len().hash(&mut hash);
        children(&app, "AXWindows").len().hash(&mut hash);

        if let Some(window) = attr(&app, "AXFocusedWindow").and_then(as_element) {
            string_attr(&window, "AXTitle").hash(&mut hash);
        }

        if let Some(focused) = attr(&app, "AXFocusedUIElement").and_then(as_element) {
            state_hash(&focused, &mut hash);
        }
    }

    let mut queue: std::collections::VecDeque<_> = target.map(|t| t.retain()).into_iter().collect();
    let mut left = CLICK_NODES;

    if let Some(target) = target {
        for name in ["AXEnabled", "AXSelected", "AXExpanded"] {
            bool_attr(target, name).hash(&mut hash);
        }
    }

    while let Some(node) = queue.pop_front() {
        state_hash(&node, &mut hash);
        left -= 1;

        if left == 0 {
            break;
        }

        queue.extend(children(&node, "AXChildren"));
    }

    hash.finish()
}

/// An element's role, names and value, without its frame.
fn state_hash(node: &AXUIElement, hash: &mut DefaultHasher) {
    for name in ["AXRole", "AXTitle", "AXValue", "AXDescription"] {
        string_attr(node, name).hash(hash);
    }
}

/// What a scroll at `point` moves: `hit`, which was under it before, and
/// what is under it now, frames and all.
fn scroll_marks(pid: i32, point: CGPoint, hit: Option<&AXUIElement>) -> u64 {
    let mut hash = DefaultHasher::new();

    if let Some(hit) = hit {
        node_hash(hit, &mut hash);
    }

    if let Some(now) = element_at(pid, point) {
        node_hash(&now, &mut hash);
    }

    hash.finish()
}

/// Asks `app` to list its web content, and says whether it was asked now.
/// Chrome and Electron apps leave pages out of the accessibility tree until
/// a client sets `AXManualAccessibility`, so a page's links and buttons
/// would only show in a screenshot. Apps that do not know the attribute
/// refuse it, which changes nothing.
fn web_content(app: &AXUIElement) -> bool {
    const NAME: &str = "AXManualAccessibility";

    if bool_attr(app, NAME) == Some(true) {
        return false;
    }

    let name = CFString::from_static_str(NAME);
    // SAFETY: the element, the name and the value are live CF objects.
    unsafe { app.set_attribute_value(&name, CFBoolean::new(true)) == AXError::Success }
}

/// Text field roles, which a click only needs to focus.
const FIELDS: [&str; 3] = ["AXTextField", "AXTextArea", "AXComboBox"];

/// Focuses `element` through accessibility when it is a text field whose
/// focus can be set. False when it is not, or the app refused.
fn focus_field(element: &AXUIElement) -> bool {
    let role = string_attr(element, "AXRole").unwrap_or_default();

    if !FIELDS.contains(&role.as_str()) || !settable(element, "AXFocused") {
        return false;
    }

    let name = CFString::from_str("AXFocused");
    // SAFETY: the element, the name and the value are live CF objects.
    let set = unsafe { element.set_attribute_value(&name, CFBoolean::new(true)) };

    // A field that took the focus only in name gets a click instead.
    match (set, bool_attr(element, "AXFocused")) {
        (AXError::Success, Some(true)) => true,
        (set, focused) => {
            log::info!(
                "focusing the field did not take ({set:?}, focused {focused:?}): clicking it"
            );
            false
        }
    }
}

/// Whether `name` can be set on `element`.
fn settable(element: &AXUIElement, name: &str) -> bool {
    let name = CFString::from_str(name);
    let mut settable: u8 = 0;
    // SAFETY: `settable` is a valid out pointer.
    let error = unsafe { element.is_attribute_settable(&name, NonNull::from(&mut settable)) };
    error == AXError::Success && settable != 0
}

/// Whether `pid` is Thingy's own process. Its windows are web views, and
/// reading their accessibility tree from a background thread is answered
/// in this process, where WebKit aborts the app; so Thingy never reads its
/// own tree.
fn own_pid(pid: i32) -> bool {
    u32::try_from(pid).is_ok_and(|pid| pid == std::process::id())
}

/// Whether `element` belongs to Thingy itself; see [`own_pid`].
fn is_own(element: &AXUIElement) -> bool {
    element_pid(element).is_some_and(own_pid)
}

/// Thingy's own process.
fn own() -> i32 {
    i32::try_from(std::process::id()).unwrap_or(-1)
}

/// The process of the app the assistant works on; see [`front_app`].
fn working_pid() -> Option<i32> {
    front_app().and_then(|(app, _)| element_pid(&app))
}

/// The process of the app in front, Thingy included.
/// The process of the app in front, for the journal.
pub(super) fn front_pid() -> Option<i32> {
    frontmost_pid()
}

fn frontmost_pid() -> Option<i32> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier())
}

/// The window `element` is in.
fn window_of_element(element: &AXUIElement) -> Option<CFRetained<AXUIElement>> {
    match string_attr(element, "AXRole").as_deref() {
        Some("AXWindow") => Some(element.retain()),
        _ => attr(element, "AXWindow").and_then(as_element),
    }
}

/// Before an action on app `pid`: in the foreground it comes to the front
/// (`come_front`); in the background it stays where it is, and becomes the
/// task's target.
pub(super) fn bring_front(pid: i32, window: Option<&AXUIElement>) {
    if background::mode().background() {
        if !own_pid(pid) {
            background::target(pid, app_name(pid));
        }

        return;
    }

    come_front(pid, window);
}

/// The name of the app with `pid`.
fn app_name(pid: i32) -> Option<String> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|app| app.localizedName())
        .map(|name| name.to_string())
}

/// Makes app `pid` the frontmost, with `window` raised as its main window
/// when given, so clicks focus it and keys go to it rather than to
/// Thingy's bar, which stays up but no longer has the keyboard. Chrome
/// also drops keys posted to it while it is behind.
fn come_front(pid: i32, window: Option<&AXUIElement>) {
    let own = own();
    let front = frontmost_pid();

    if own_pid(pid) {
        return;
    }

    if !hands::needs_front(front, pid, own) {
        if let Some(window) = window {
            raise(window);
        }

        return;
    }

    let activated =
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid).is_some_and(|app| {
            // macOS 14 and later ignore IgnoringOtherApps; 13 needs it.
            #[allow(deprecated)]
            app.activateWithOptions(NSApplicationActivationOptions::ActivateIgnoringOtherApps)
        });

    if let Some(window) = window {
        raise(window);
    }

    // macOS may refuse or ignore the activation, as when Thingy is not
    // active itself: the app is then asked through accessibility.
    let now = match activated {
        true => wait_front(pid, FRONT_WAIT / 2),
        false => frontmost_pid(),
    };
    let now = match now == Some(pid) {
        true => now,
        false => {
            // SAFETY: making an element for a pid has no preconditions.
            let app = unsafe { AXUIElement::new_application(pid) };
            // SAFETY: `app` is a live element.
            unsafe { app.set_messaging_timeout(AX_TIMEOUT) };
            let name = CFString::from_static_str("AXFrontmost");
            // SAFETY: the element, the name and the value are live CF objects.
            let set = unsafe { app.set_attribute_value(&name, CFBoolean::new(true)) };
            log::info!(
                "macOS did not activate app {pid} (activated {activated}); asked through \
                 accessibility: {set:?}"
            );
            wait_front(pid, FRONT_WAIT / 2)
        }
    };

    match now == Some(pid) {
        true => log::info!(
            "brought app {pid} to the front, from {}",
            front_name(front, own)
        ),
        false => log::info!(
            "could not bring app {pid} to the front: {} stayed there",
            front_name(now, own)
        ),
    }
}

/// Waits up to `wait` for app `pid` to be the frontmost, then says which
/// app is.
fn wait_front(pid: i32, wait: Duration) -> Option<i32> {
    let until = Instant::now() + wait;

    loop {
        let now = frontmost_pid();

        if now == Some(pid) || Instant::now() >= until {
            return now;
        }

        sleep(FRONT_CHECK_EVERY);
    }
}

/// How the log names the app in front: Thingy, or by its process.
fn front_name(front: Option<i32>, own: i32) -> String {
    match front {
        Some(pid) if pid == own => "Thingy".to_owned(),
        Some(pid) => format!("app {pid}"),
        None => "no app".to_owned(),
    }
}

/// Raises `window` above its app's others and makes it the main one.
fn raise(window: &AXUIElement) {
    if bool_attr(window, "AXMain") != Some(true) {
        let name = CFString::from_static_str("AXMain");
        // SAFETY: the element, the name and the value are live CF objects.
        unsafe { window.set_attribute_value(&name, CFBoolean::new(true)) };
        let action = CFString::from_static_str("AXRaise");
        // SAFETY: the element and the action name are live CF objects.
        unsafe { window.perform_action(&action) };
    }
}

/// The process `element` belongs to.
pub(super) fn element_pid(element: &AXUIElement) -> Option<i32> {
    let mut pid: i32 = 0;
    // SAFETY: `pid` is a valid out pointer.
    let error = unsafe { element.pid(NonNull::from(&mut pid)) };
    (error == AXError::Success && pid > 0).then_some(pid)
}

/// Types `text` into `field`, which holds `before`, by setting its
/// selected text, which puts it at the caret, else its whole value, when
/// the field allows it. Says how it went, logging why it did not.
fn type_through_accessibility(field: &AXUIElement, text: &str, before: &str) -> Landing {
    if !settable(field, "AXSelectedText") && !settable(field, "AXValue") {
        log::info!("typing through accessibility: the field's text cannot be set");
        return Landing::Nothing;
    }

    // As the selection, so it goes in at the caret, then as the whole value.
    if set_text(field, "AXSelectedText", text) && shows(field, text, before) {
        return Landing::Landed;
    }

    let now = string_attr(field, "AXValue").unwrap_or_default();

    // It went in after all, only late, or some other way: typing it again
    // would double it.
    if now != before {
        return hands::landing(text, before, &now);
    }

    let whole = hands::with_typed(before, text);

    if set_text(field, "AXValue", &whole) && shows(field, text, before) {
        return Landing::Landed;
    }

    let now = string_attr(field, "AXValue").unwrap_or_default();

    if now == before {
        log::info!("typing through accessibility: the field refused the text or kept its own");
    }

    hands::landing(text, before, &now)
}

/// Sets `name` on `element` to `text`, when it can be set.
fn set_text(element: &AXUIElement, name: &str, text: &str) -> bool {
    if !settable(element, name) {
        return false;
    }

    let name = CFString::from_str(name);
    let value = CFString::from_str(text);
    // SAFETY: the element, the name and the value are live CF objects.
    unsafe { element.set_attribute_value(&name, &value) == AXError::Success }
}

/// Waits up to `TYPE_CHECK` for `field`, which held `before`, to show
/// `text` typed into it.
fn shows(field: &AXUIElement, text: &str, before: &str) -> bool {
    let until = Instant::now() + TYPE_CHECK;

    loop {
        let now = string_attr(field, "AXValue").unwrap_or_default();

        if hands::typed(text, before, &now) {
            return true;
        }

        if Instant::now() >= until {
            return false;
        }

        sleep(TYPE_CHECK_EVERY);
    }
}

/// Whether `element` is a browser's address bar.
fn address_bar(element: &AXUIElement) -> bool {
    if string_attr(element, "AXRole").as_deref() != Some("AXTextField") {
        return false;
    }

    ["AXDescription", "AXTitle", "AXIdentifier"]
        .into_iter()
        .filter_map(|name| string_attr(element, name))
        .any(|text| {
            let text = text.to_lowercase();
            text.contains("address") || text.contains("smart search")
        })
}

/// Where the pointer is, in points from the main display's top left.
pub fn pointer() -> Option<(f64, f64)> {
    CGEvent::new(None).map(|event| {
        let at = CGEvent::location(Some(&event));
        (at.x, at.y)
    })
}

/// The down and up events of a click at `point`, handed to `post` in order.
fn each_click(
    point: CGPoint,
    button: MouseButton,
    count: u8,
    post: impl Fn(Option<CFRetained<CGEvent>>),
) {
    let (down, up, which) = match button {
        MouseButton::Left => (
            CGEventType::LeftMouseDown,
            CGEventType::LeftMouseUp,
            CGMouseButton::Left,
        ),
        MouseButton::Right => (
            CGEventType::RightMouseDown,
            CGEventType::RightMouseUp,
            CGMouseButton::Right,
        ),
    };

    for click in 1..=count {
        for kind in [down, up] {
            let event = CGEvent::new_mouse_event(None, kind, point, which);
            CGEvent::set_integer_value_field(
                event.as_deref(),
                CGEventField::MouseEventClickState,
                i64::from(click),
            );
            post(event);
        }
    }
}

fn flags(modifiers: &[Modifier]) -> CGEventFlags {
    modifiers
        .iter()
        .fold(CGEventFlags::empty(), |flags, modifier| {
            flags
                | match modifier {
                    Modifier::Command => CGEventFlags::MaskCommand,
                    Modifier::Shift => CGEventFlags::MaskShift,
                    Modifier::Option => CGEventFlags::MaskAlternate,
                    Modifier::Control => CGEventFlags::MaskControl,
                    Modifier::Function => CGEventFlags::MaskSecondaryFn,
                }
        })
}

pub(super) fn key(press: &KeyPress) -> Reply {
    let Some(code) = keys::code(&press.key) else {
        return failed(format!("{:?} is not a key this Mac knows.", press.key));
    };

    // In the background the key goes to the target alone, as its own
    // action when it has one, else as events posted to it.
    if background::mode().background()
        && let Some(pid) = background::background_target().or_else(working_pid)
    {
        bring_front(pid, None);
        return key_behind(pid, press, code);
    }

    // Keys go to the app in front, which must be the one worked on: with
    // Thingy's bar in front, they would go to the bar.
    if let Some(pid) = working_pid() {
        bring_front(pid, None);
    }

    if frontmost_pid().is_some_and(own_pid) {
        log::info!("did not press {press}: Thingy stayed in front");
        return failed(format!(
            "Did not press {press}: Thingy stayed in front of the app, so the key would have \
             gone to Thingy."
        ));
    }

    if let Some(action) = key_action(press) {
        return done(format!("Pressed {press} ({action})."));
    }

    let mut flags = flags(&press.modifiers);

    if press.key == "+" {
        flags |= CGEventFlags::MaskShift;
    }

    for down in [true, false] {
        let event = CGEvent::new_keyboard_event(None, code, down);
        CGEvent::set_flags(event.as_deref(), flags);
        post(event);
    }

    done(format!("Pressed {press}."))
}

/// Presses `press` (key `code`) in app `pid` working in the background:
/// the focused element's own action for Return or Escape, else the key's
/// events posted to the app alone, or, when the setting allows it, real
/// keys once the app came forward.
fn key_behind(pid: i32, press: &KeyPress, code: u16) -> Reply {
    let mode = background::mode();
    let app = app_name(pid).unwrap_or_else(|| "the app".to_owned());
    let mut flags = flags(&press.modifiers);

    if press.key == "+" {
        flags |= CGEventFlags::MaskShift;
    }

    let post_key = |post: &dyn Fn(Option<CFRetained<CGEvent>>)| {
        for down in [true, false] {
            let event = CGEvent::new_keyboard_event(None, code, down);
            CGEvent::set_flags(event.as_deref(), flags);
            post(event);
        }
    };

    for route in background::routes(mode, Action::Key, Place::default()) {
        match route {
            Route::Accessibility => {
                if let Some(action) = key_action(press) {
                    log::info!("pressed {press} in the background as {action}");
                    return done(format!(
                        "Pressed {press} ({action}) in {app}, in the background."
                    ));
                }
            }
            Route::Posted => {
                post_key(&|event| post_to(pid, None, event));
                log::info!("pressed {press} with events sent to {app}, in the background");
                return done(format!("Pressed {press} in {app}, in the background."));
            }
            Route::Chrome | Route::Real => {}
        }
    }

    match background::fallback(mode, None) {
        Fallback::BringForward => {
            come_front(pid, None);
            post_key(&|event| post(event));
            done(format!("Pressed {press} in {app}, brought forward for it."))
        }
        Fallback::Refuse(refusal) => failed(refusal.reason(&format!("press {press}"), &app)),
        Fallback::Nothing => failed(format!("Did not press {press}.")),
    }
}

/// Return or Escape alone as the focused element's own confirm or cancel,
/// when it has one: named, when it ran. A browser's address bar gets the
/// key itself, as only a typed Return opens the page.
fn key_action(press: &KeyPress) -> Option<&'static str> {
    let action = match (press.key.as_str(), press.modifiers.is_empty()) {
        ("return", true) => "AXConfirm",
        ("escape", true) => "AXCancel",
        _ => return None,
    };
    let front = NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier());

    // The target's own focused element, behind the user's front app.
    if background::background_target().is_none() && front.is_some_and(own_pid) {
        return None;
    }

    let focused = focused_element()?;

    if is_own(&focused) || address_bar(&focused) || !has_action(&focused, action) {
        return None;
    }

    let name = CFString::from_static_str(action);
    // SAFETY: the element and the action name are live CF objects.
    (unsafe { focused.perform_action(&name) } == AXError::Success).then_some(action)
}

fn type_text(text: &str) -> Reply {
    let count = text.chars().count();
    let field = focused_element().filter(|field| !is_own(field));

    // Keys go to the app in front: the field's app comes there first.
    let pid = field.as_deref().and_then(element_pid).or_else(working_pid);

    if let Some(pid) = pid {
        bring_front(pid, None);
    }

    let mut front = frontmost_pid();
    let thingy_front = front.is_some_and(own_pid);
    let behind = background::background_target().is_some();
    let Some(field) = field else {
        // In the background, keys go to the target alone.
        if let Some(pid) = pid.filter(|_| behind) {
            if !keys(text, |event| post_to(pid, None, event)) {
                return stopped_typing(count);
            }

            log::info!(
                "typed as keys sent to the app in the background, with no field to read back"
            );
            return done(format!("Typed {count} characters, in the background."));
        }

        if thingy_front {
            log::info!("typing failed: no field has the focus, and Thingy stayed in front");
            return failed(
                "Nothing has the keyboard focus to type into, and Thingy stayed in front. Click \
                 the field first.",
            );
        }

        if !keys(text, post) {
            return stopped_typing(count);
        }

        log::info!("typed as real keys with no focused field to read back");
        return done(format!("Typed {count} characters."));
    };
    let role = string_attr(&field, "AXRole").unwrap_or_default();
    let web = in_web_page(&field);

    // A field whose text cannot be read, such as a password field, is
    // trusted to take it.
    let Some(before) = string_attr(&field, "AXValue") else {
        if !web && !text.contains('\n') && set_text(&field, "AXSelectedText", text) {
            log::info!("typed through accessibility into a {role} that cannot be read back");
            return done(format!("Typed {count} characters."));
        }

        if let Some(pid) = pid.filter(|_| behind) {
            if !keys(text, |event| post_to(pid, None, event)) {
                return stopped_typing(count);
            }

            log::info!("typed as keys sent to the app in the background into a {role}");
            return done(format!("Typed {count} characters, in the background."));
        }

        if thingy_front {
            log::info!("typing failed: a {role} that cannot be read back, and Thingy in front");
            return failed(format!(
                "Did not type {count} characters: Thingy stayed in front of the app, so the keys \
                 would have gone to Thingy."
            ));
        }

        if !keys(text, post) {
            return stopped_typing(count);
        }

        log::info!("typed as real keys into a {role} that cannot be read back");
        return done(format!("Typed {count} characters."));
    };

    let mut tried = Vec::new();
    let mode = background::mode();
    let mut ways =
        background::typing_ways(mode, hands::typing_ways(web, address_bar(&field), text));
    let mut forward = behind;

    while let Some(way) = (!ways.is_empty()).then(|| ways.remove(0)) {
        let landing = match way {
            Way::Accessibility => type_through_accessibility(&field, text, &before),
            Way::PostedKeys => match pid {
                Some(pid) => {
                    if !keys(text, |event| post_to(pid, None, event)) {
                        return stopped_typing(count);
                    }

                    keys_landed(&field, text, &before)
                }
                None => {
                    tried.push(format!("{way}: the field has no app"));
                    continue;
                }
            },
            Way::RealKeys if thingy_front || front != pid => {
                tried.push(format!("{way}: {} is in front", front_name(front, own())));
                continue;
            }
            Way::RealKeys => {
                if !keys(text, post) {
                    return stopped_typing(count);
                }

                keys_landed(&field, text, &before)
            }
        };

        match landing {
            Landing::Landed => {
                log::info!("typed as {way} into a {role} (web page: {web})");
                return done(format!("Typed {count} characters."));
            }
            Landing::Other => {
                log::info!("typing as {way} changed the {role}, not as typed");
                return typed_wrong(&field, count);
            }
            Landing::Nothing => tried.push(format!("{way}: the field did not change")),
        }

        // Past the background's ways, real keys once the app came forward,
        // when the setting allows it.
        if ways.is_empty() && forward {
            forward = false;

            match (background::fallback(mode, None), pid) {
                (Fallback::BringForward, Some(pid)) => {
                    log::info!("typing in the background did not land; bringing app {pid} forward");
                    come_front(pid, None);
                    front = frontmost_pid();
                    ways.push(Way::RealKeys);
                }
                (Fallback::Refuse(refusal), _) => {
                    log::info!(
                        "typing in the background did not land: {}",
                        tried.join("; ")
                    );
                    let app = pid
                        .and_then(app_name)
                        .unwrap_or_else(|| "the app".to_owned());
                    return failed(refusal.reason(&format!("type {count} characters"), &app));
                }
                _ => {}
            }
        }
    }

    log::info!(
        "typing failed into a {role} (web page: {web}, {} characters before): {}",
        before.chars().count(),
        tried.join("; ")
    );
    let why = match thingy_front {
        true => " Thingy stayed in front of the app, so real keys were not sent.",
        false => " Click the field to focus it, or open a web address with open.",
    };
    failed(format!(
        "Typed {count} characters, but the focused field still shows {before:?}: the text did \
         not go in.{why}"
    ))
}

/// Waits up to `KEYS_CHECK` for `field`, which held `before`, to show
/// `text`, then says how it went.
fn keys_landed(field: &AXUIElement, text: &str, before: &str) -> Landing {
    let until = Instant::now() + KEYS_CHECK;

    loop {
        let now = string_attr(field, "AXValue").unwrap_or_default();
        let landing = hands::landing(text, before, &now);

        if landing == Landing::Landed || Instant::now() >= until {
            return landing;
        }

        sleep(TYPE_CHECK_EVERY);
    }
}

/// Typing stopped partway: the user said stop, pressed Escape or took over.
fn stopped_typing(count: usize) -> Reply {
    log::info!("typing stopped partway: the user stopped it");
    failed(format!(
        "Stopped typing the {count} characters partway: the user stopped it or took over. Do \
         not type them again unless asked."
    ))
}

/// Typed keys changed `field`, but it does not show the text.
fn typed_wrong(field: &AXUIElement, count: usize) -> Reply {
    let now = string_attr(field, "AXValue").unwrap_or_default();
    let now = privacy::shown(&now);
    log::info!("typed keys changed the field, not as typed");
    failed(format!(
        "Typed {count} characters, but the focused field shows {now:?}; look before typing again."
    ))
}

/// Types `text` as key events handed to `post`, a line break as Return.
/// Stops between keys once told to (`hands::abort`), and says whether it
/// typed it all.
fn keys(text: &str, post: impl Fn(Option<CFRetained<CGEvent>>)) -> bool {
    let started = hands::aborts();

    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            if hands::aborted_since(started) {
                return false;
            }

            for down in [true, false] {
                post(CGEvent::new_keyboard_event(None, 0x24, down));
            }
        }

        let units: Vec<u16> = line.encode_utf16().collect();

        for chunk in units.chunks(TYPE_CHUNK) {
            // A key goes down and up whole, so none is left held.
            if hands::aborted_since(started) {
                return false;
            }

            for down in [true, false] {
                let event = CGEvent::new_keyboard_event(None, 0, down);
                // SAFETY: the pointer and length describe `chunk`, which
                // outlives the call.
                unsafe {
                    CGEvent::keyboard_set_unicode_string(
                        event.as_deref(),
                        chunk.len() as _,
                        chunk.as_ptr(),
                    );
                }
                post(event);
            }
        }
    }

    true
}

/// The element with keyboard focus in the app being worked on, else
/// system-wide.
fn focused_element() -> Option<CFRetained<AXUIElement>> {
    let target =
        front_app().and_then(|(app, _)| attr(&app, "AXFocusedUIElement").and_then(as_element));

    // The system's focus is the user's own in the background.
    if background::background_target().is_some() {
        return target;
    }

    target.or_else(|| {
        // SAFETY: creates a new owned system-wide element.
        let system = unsafe { AXUIElement::new_system_wide() };
        attr(&system, "AXFocusedUIElement").and_then(as_element)
    })
}

pub(super) fn open(target: &str) -> Reply {
    let target = target.trim();

    if target.is_empty() {
        return failed("Open what? Name an app or a URL.");
    }

    if background::mode().background() {
        return behind::open(target);
    }

    let web = target.starts_with("http://") || target.starts_with("https://");

    // A page already open in Chrome comes to the front: `open` would make
    // another tab, or a window. A site's front page reuses any tab on it.
    if web && super::chrome::focus_open(&super::chrome::osascript, target).is_some() {
        return done(format!(
            "{target} was already open in Chrome, so its tab was brought to the front."
        ));
    }

    // A blank tab in front takes the page, rather than another tab opening.
    if web && super::chrome::open_in_blank(&super::chrome::osascript, target).is_some() {
        return done(format!("Opened {target} in the blank tab in front."));
    }

    let tries: &[&[&str]] = if target.contains("://") {
        &[&[]]
    } else if target.contains('.') && !target.contains(' ') {
        &[&["-a"], &["-b"]]
    } else {
        &[&["-a"]]
    };
    let mut last = String::new();

    for args in tries {
        match Command::new("open").args(*args).arg(target).output() {
            Ok(out) if out.status.success() => return done(format!("Opened {target}.")),
            Ok(out) => last = String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            Err(e) => last = e.to_string(),
        }
    }

    failed(format!("Could not open {target}: {last}"))
}

/// A fingerprint of what the frontmost app shows: which app, its focused
/// window's title and frame, its focused element and the first
/// `GLANCE_NODES` elements of that window, with `also` when given. Cheap
/// enough to take every `GLANCE_EVERY`.
fn glance(also: Option<&AXUIElement>) -> u64 {
    let mut hash = DefaultHasher::new();

    if let Some(also) = also {
        node_hash(also, &mut hash);
    }

    // In the background, the user switching apps changes nothing of the
    // target's.
    if background::background_target().is_none() {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .map(|app| app.processIdentifier())
            .hash(&mut hash);
    }

    let Some((app, _)) = front_app() else {
        return hash.finish();
    };
    element_pid(&app).hash(&mut hash);

    if let Some(focused) = attr(&app, "AXFocusedUIElement").and_then(as_element) {
        node_hash(&focused, &mut hash);
    }

    let Some(window) = attr(&app, "AXFocusedWindow").and_then(as_element) else {
        return hash.finish();
    };
    let mut left = GLANCE_NODES;
    let mut queue = std::collections::VecDeque::from([window]);

    while let Some(node) = queue.pop_front() {
        node_hash(&node, &mut hash);
        left -= 1;

        if left == 0 {
            break;
        }

        queue.extend(children(&node, "AXChildren"));
    }

    hash.finish()
}

fn node_hash(node: &AXUIElement, hash: &mut DefaultHasher) {
    for name in ["AXRole", "AXTitle", "AXValue", "AXDescription"] {
        string_attr(node, name).hash(hash);
    }

    bool_attr(node, "AXEnabled").hash(hash);

    if let Some((origin, size)) = frame(node) {
        for side in [origin.x, origin.y, size.width, size.height] {
            (side.round() as i64).hash(hash);
        }
    }
}

/// App windows on screen, frontmost first.
fn app_windows() -> Vec<AppWindow> {
    windows_with_numbers(true)
}

/// The windows on screen, frontmost first, as `on_screen` lists them.
fn windows_with_numbers(apps_only: bool) -> Vec<AppWindow> {
    on_screen(apps_only)
        .into_iter()
        .map(|(window, number)| AppWindow {
            pid: window.pid,
            number,
            frame: Rect {
                x: f64::from(window.x),
                y: f64::from(window.y),
                width: f64::from(window.width),
                height: f64::from(window.height),
            },
        })
        .collect()
}

/// The app at `point` and its window's number: the frontmost app window
/// there that is not Thingy's.
pub(super) fn app_window_at(point: CGPoint) -> Option<(i32, i64)> {
    let own = i32::try_from(std::process::id()).unwrap_or(-1);
    hands::window_at(&app_windows(), own, point.x, point.y)
        .map(|window| (window.pid, window.number))
}

/// The app a point is for: in the background, the target's when its window
/// is there, even under the user's own window, and none elsewhere, so a
/// point never reaches the user's own app; else the frontmost app's window
/// there.
fn app_for(point: CGPoint) -> Option<i32> {
    match background::background_target() {
        Some(pid) => app_windows()
            .iter()
            .any(|window| window.pid == pid && window.frame.holds(point.x, point.y))
            .then_some(pid),
        None => app_window_at(point).map(|(pid, _)| pid),
    }
}

/// The number of `pid`'s window an event at `point` is for.
fn window_of(pid: i32, point: CGPoint) -> Option<i64> {
    hands::window_of(&app_windows(), pid, point.x, point.y)
}

/// The windows on screen; a blocked app's show without their titles.
fn windows() -> Reply {
    let windows = listed_windows(true)
        .into_iter()
        .map(|mut window| {
            window.title = match blocked_app(window.pid) {
                Some(_) => String::new(),
                None => privacy::shown(&window.title).into_owned(),
            };
            window
        })
        .collect();
    Reply::Windows { windows }
}

/// The name of the app with `pid` when the privacy shield blocks it.
fn blocked_app(pid: i32) -> Option<String> {
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
    let name = app
        .localizedName()
        .map(|name| name.to_string())
        .unwrap_or_default();
    let bundle = app
        .bundleIdentifier()
        .map(|id| id.to_string())
        .unwrap_or_default();
    privacy::blocked(&name, &bundle).then_some(name)
}

/// The windows on screen, frontmost first: only apps' own windows when
/// `apps_only`, else every layer, menus and panels too.
fn listed_windows(apps_only: bool) -> Vec<Window> {
    on_screen(apps_only)
        .into_iter()
        .map(|(window, _)| window)
        .collect()
}

/// The windows on screen as `listed_windows` has them, with their numbers.
fn on_screen(apps_only: bool) -> Vec<(Window, i64)> {
    let options =
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(options, kCGNullWindowID) else {
        return Vec::new();
    };
    // SAFETY: the window list is an array of dictionaries keyed by strings.
    let list = unsafe { list.cast_unchecked::<CFDictionary>() };
    let mut windows = Vec::new();

    for info in list.iter() {
        // SAFETY: as above, the keys are CFStrings and values CF objects.
        let info = unsafe { info.cast_unchecked::<CFString, CFType>() };
        // SAFETY (each key): a constant CFString Core Graphics exports.
        let layer = unsafe { kCGWindowLayer };
        let owner = unsafe { kCGWindowOwnerName };
        let name = unsafe { kCGWindowName };
        let pid = unsafe { kCGWindowOwnerPID };
        let bounds = unsafe { kCGWindowBounds };
        let window_number = unsafe { kCGWindowNumber };
        let number = |key: &CFString| {
            info.get(key)
                .and_then(|v| v.downcast_ref::<CFNumber>().and_then(CFNumber::as_i64))
        };
        let text = |key: &CFString| {
            info.get(key)
                .and_then(|v| v.downcast_ref::<CFString>().map(ToString::to_string))
        };
        // Layer 0 holds app windows; the rest are menus, the Dock and such.
        if apps_only && number(layer) != Some(0) {
            continue;
        }

        let rect = info
            .get(bounds)
            .and_then(|v| v.downcast::<CFDictionary>().ok());
        let side = |key: &'static str| {
            rect.as_ref()
                .and_then(|rect| {
                    // SAFETY: a bounds dictionary maps strings to numbers.
                    let rect = unsafe { rect.cast_unchecked::<CFString, CFType>() };
                    rect.get(&CFString::from_static_str(key))
                })
                .and_then(|v| v.downcast_ref::<CFNumber>().and_then(CFNumber::as_f64))
                .map_or(0, |n| n.round() as i32)
        };
        let listed = Window {
            app: text(owner).unwrap_or_default(),
            title: text(name).unwrap_or_default(),
            pid: number(pid).and_then(|p| i32::try_from(p).ok()).unwrap_or(0),
            x: side("X"),
            y: side("Y"),
            width: side("Width"),
            height: side("Height"),
        };
        windows.push((listed, number(window_number).unwrap_or(0)));

        if windows.len() >= MAX_WINDOWS {
            break;
        }
    }

    windows
}

/// What working in the background needs of this Mac.
#[path = "behind.rs"]
mod behind;
