//! What working in the background (`super::background`) needs of this
//! Mac: whose window covers a spot of the target's, a click through a
//! Chrome page's own script, opening without coming to the front, and a
//! picture of the target's window behind the user's.

use super::*;
use crate::desktop::background::{self as work, Shown};

/// The app of the user's window over `point` in front of app `pid`'s
/// window there, when one is.
pub(super) fn covered(pid: i32, point: CGPoint) -> Option<String> {
    let windows: Vec<Shown> = listed_windows(true)
        .into_iter()
        .map(|window| Shown {
            pid: window.pid,
            app: window.app,
            frame: Rect {
                x: f64::from(window.x),
                y: f64::from(window.y),
                width: f64::from(window.width),
                height: f64::from(window.height),
            },
        })
        .collect();
    work::covered_by(&windows, pid, own(), point.x, point.y)
}

/// Clicks what is at `point` in the Chrome page `element` is on, with the
/// page's own script, in the tab its window shows: Chrome need not come
/// forward, and the pointer stays. Says whether it clicked.
pub(super) fn click_page(element: &AXUIElement, point: CGPoint) -> bool {
    let Some(area) = web_area(element).and_then(|area| frame(&area)) else {
        return false;
    };
    let (origin, size) = area;

    if size.width <= 0.0 || size.height <= 0.0 {
        return false;
    }

    let across = (point.x - origin.x) / size.width;
    let down = (point.y - origin.y) / size.height;
    let title = window_of_element(element)
        .and_then(|window| string_attr(&window, "AXTitle"))
        .unwrap_or_default();

    match crate::desktop::chrome::click_at(&crate::desktop::chrome::osascript, &title, across, down)
    {
        Ok(detail) => {
            log::info!("clicked a Chrome page through its script: {detail}");
            true
        }
        Err(reason) => {
            log::info!("could not click the Chrome page through its script: {reason}");
            false
        }
    }
}

/// The web area `element` is in.
fn web_area(element: &AXUIElement) -> Option<CFRetained<AXUIElement>> {
    let mut node = Some(element.retain());

    for _ in 0..=WEB_DEPTH {
        let each = node?;

        if string_attr(&each, "AXRole").as_deref() == Some("AXWebArea") {
            return Some(each);
        }

        node = attr(&each, "AXParent").and_then(as_element);
    }

    None
}

/// Opens `target`, an app or an address, without bringing anything to the
/// front, and makes what opened the task's target.
pub(super) fn open(target: &str) -> Reply {
    let web = target.starts_with("http://") || target.starts_with("https://");

    // A page goes in a new tab of Chrome's front window, which stays
    // behind; Chrome's `open` makes no window come forward.
    if web && let Some(pid) = running("com.google.Chrome") {
        let run = &crate::desktop::chrome::osascript;

        if let Reply::Done { detail } = crate::desktop::chrome::handle(
            Request::BrowserOpen {
                url: target.to_owned(),
                tab: None,
            },
            run,
        ) {
            work::target(pid, Some("Google Chrome".to_owned()));
            return done(format!(
                "{detail} Chrome stays behind: Thingy works in the background."
            ));
        }
    }

    let tries: &[&[&str]] = if target.contains("://") {
        &[&["-g"]]
    } else if target.contains('.') && !target.contains(' ') {
        &[&["-g", "-a"], &["-g", "-b"]]
    } else {
        &[&["-g", "-a"]]
    };
    let mut last = String::new();

    for args in tries {
        match Command::new("open").args(*args).arg(target).output() {
            Ok(out) if out.status.success() => {
                if let Some((pid, name)) = opened_app(target) {
                    log::info!("opened {target} in the background: app {pid}");
                    work::target(pid, Some(name));
                }

                return done(format!(
                    "Opened {target} behind the user's window: Thingy works in the background."
                ));
            }
            Ok(out) => last = String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            Err(e) => last = e.to_string(),
        }
    }

    failed(format!("Could not open {target}: {last}"))
}

/// The process of the running app with bundle identifier `bundle`.
fn running(bundle: &str) -> Option<i32> {
    NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .find(|app| {
            app.bundleIdentifier()
                .is_some_and(|id| id.to_string() == bundle)
        })
        .map(|app| app.processIdentifier())
}

/// The app `open` opened for `target`, by name or bundle identifier, as
/// soon as it runs.
pub(super) fn opened_app(target: &str) -> Option<(i32, String)> {
    let wanted = target.trim_end_matches(".app").to_lowercase();
    let until = Instant::now() + FRONT_WAIT;

    loop {
        let found = NSWorkspace::sharedWorkspace()
            .runningApplications()
            .iter()
            .find(|app| {
                let name = app.localizedName().map(|n| n.to_string().to_lowercase());
                let bundle = app.bundleIdentifier().map(|b| b.to_string().to_lowercase());
                name.as_deref() == Some(wanted.as_str())
                    || bundle.as_deref() == Some(wanted.as_str())
            })
            .map(|app| {
                let name = app
                    .localizedName()
                    .map(|n| n.to_string())
                    .unwrap_or_default();
                (app.processIdentifier(), name)
            });

        if found.is_some() || Instant::now() >= until {
            return found;
        }

        sleep(FRONT_CHECK_EVERY);
    }
}

/// A picture of app `pid`'s frontmost window, behind the user's or not, at
/// most `max_side` pixels on its longer side, with the pointer when
/// `cursor`. Its `display` is the window's frame in global points. A
/// window the privacy shield blocks is refused.
pub(super) fn window_shot(pid: i32, max_side: u32, cursor: bool) -> Result<Shot, String> {
    if let Some(name) = blocked_app(pid) {
        return Err(format!(
            "{name} is private: the privacy shield keeps Thingy from seeing it."
        ));
    }

    let window = app_windows()
        .into_iter()
        .find(|window| window.pid == pid)
        .ok_or("The app Thingy works on has no window on screen.")?;
    let number = u32::try_from(window.number).map_err(|_| "The window has no number.")?;
    let frame = window.frame;
    let longest = frame.width.max(frame.height);

    if longest <= 0.0 {
        return Err("The window has no size.".to_owned());
    }

    let factor = (f64::from(max_side) / longest).min(1.0);
    let (width, height) = (pixels(frame.width * factor), pixels(frame.height * factor));
    let image = capture_with(
        Source::Window(number),
        width,
        height,
        is_hidden,
        cursor,
        |image| Ok(SentImage(image.retain())),
    )?;
    Ok(Shot {
        image,
        display: Display {
            x: frame.x,
            y: frame.y,
            width: frame.width,
            height: frame.height,
        },
    })
}
