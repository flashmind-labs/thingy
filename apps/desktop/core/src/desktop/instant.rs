//! Instant commands the desktop runs itself, with no request on the desktop
//! link: quitting an app, closing a site's tabs, moving the front window,
//! the video in the browser and taking back the last task. What a request
//! does instead (open, scroll, a key) goes through `hands::run_here`. The
//! window and video steps follow Benson's (MIT); see THIRD_PARTY_NOTICES.

use super::hands::Rect;
use thingy_live::{Action, Tile, Video};
use thingy_proto::desktop::Reply;

/// Words in a browser window's title that say a video plays in it, whose
/// own keys pause it, seek it and put it full screen.
const VIDEO_SITES: &[&str] = &[
    "youtube",
    "twitch",
    "netflix",
    "vimeo",
    "prime video",
    "disney",
];

/// Browsers by the names macOS gives their apps.
const BROWSERS: &[&str] = &[
    "Google Chrome",
    "Safari",
    "Arc",
    "Brave Browser",
    "Firefox",
    "Microsoft Edge",
    "Orion",
];

/// Runs `action`, one the desktop does itself. Blocks.
pub fn run(action: &Action) -> Reply {
    #[cfg(target_os = "macos")]
    return mac::run(action);
    #[cfg(not(target_os = "macos"))]
    return Reply::Failed {
        reason: format!("This computer cannot do {action:?}."),
        missing: None,
    };
}

/// Where `tile` puts a window on a screen whose free area is `area`, in
/// points from the top left of the main display.
pub fn tiled(area: Rect, tile: Tile) -> Rect {
    let half = (area.width / 2.0).floor();

    match tile {
        Tile::LeftHalf => Rect {
            width: half,
            ..area
        },
        Tile::RightHalf => Rect {
            x: area.x + half,
            width: area.width - half,
            ..area
        },
        Tile::Fill => area,
    }
}

/// Whether a browser window titled `title` plays a video, for `video`: any
/// video site for full screen, YouTube for the rest, whose keys are known.
pub fn video_in(title: &str, video: Option<Video>) -> bool {
    let title = title.to_lowercase();

    match video {
        Some(_) => title.contains("youtube"),
        None => VIDEO_SITES.iter().any(|site| title.contains(site)),
    }
}

/// The key a YouTube page takes for `video`.
pub fn video_key(video: Video) -> String {
    match video {
        Video::PlayPause => "k".to_owned(),
        Video::Forward => "l".to_owned(),
        Video::Back => "j".to_owned(),
        Video::Seek(tenth) => tenth.min(9).to_string(),
    }
}

/// Whether app `name` is a web browser.
pub fn is_browser(name: &str) -> bool {
    BROWSERS
        .iter()
        .any(|browser| browser.eq_ignore_ascii_case(name))
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{Rect, is_browser, tiled, video_in, video_key};
    use crate::desktop::{
        chrome,
        journal::{Entry, Undo, journal},
        mac::{self, as_element, attr, element_pid, string_attr},
    };
    use dispatch2::run_on_main;
    use objc2_app_kit::{NSEvent, NSRunningApplication, NSScreen, NSWorkspace};
    use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
    use objc2_core_foundation::{CFBoolean, CFRetained, CFString, CGPoint, CGSize};
    use std::ptr::NonNull;
    use thingy_live::{Action, Tile, Video};
    use thingy_proto::desktop::{KeyPress, Reply};

    pub fn run(action: &Action) -> Reply {
        match action {
            Action::Quit(name) => quit(name),
            Action::CloseSite(url) => close_site(url),
            Action::Tile(tile) => tile_front(*tile),
            Action::FullScreen => full_screen(),
            Action::Video(video) => video_step(*video),
            Action::Rewind => rewind(),
            other => failed(format!("{other:?} runs as a request, not here.")),
        }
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

    fn press(keys: &str) -> Reply {
        match keys.parse::<KeyPress>() {
            Ok(press) => mac::key(&press),
            Err(e) => failed(format!("{keys}: {e}")),
        }
    }

    /// Quits the running app named `name`, never Thingy or the Finder.
    fn quit(name: &str) -> Reply {
        let own = i32::try_from(std::process::id()).unwrap_or(-1);
        let apps = NSWorkspace::sharedWorkspace().runningApplications();
        let app = apps.iter().find(|app| {
            app.localizedName()
                .is_some_and(|named| named.to_string().eq_ignore_ascii_case(name))
        });
        let Some(app) = app else {
            return failed(format!("{name} is not running."));
        };
        let finder = app
            .bundleIdentifier()
            .is_some_and(|id| id.to_string() == "com.apple.finder");

        if app.processIdentifier() == own || finder {
            return failed(format!("Thingy does not quit {name}."));
        }

        let named = app
            .localizedName()
            .map_or_else(|| name.to_owned(), |named| named.to_string());

        if !app.terminate() {
            return failed(format!("{named} did not quit."));
        }

        journal().record(Entry::Quit { app: named.clone() });
        done(format!("Quit {named}."))
    }

    fn close_site(url: &str) -> Reply {
        let closed = chrome::close_site(&chrome::osascript, url);

        match closed.len() {
            0 => failed(format!("No Chrome tab is on {url}.")),
            1 => done(format!("Closed the tab on {url}.")),
            n => done(format!("Closed {n} tabs on {url}.")),
        }
    }

    /// The app in front and its focused window, never Thingy's.
    fn front_window() -> Option<(i32, Option<String>, CFRetained<AXUIElement>)> {
        let (app, name) = mac::front_app()?;
        let pid = element_pid(&app)?;
        let window = attr(&app, "AXFocusedWindow").and_then(as_element)?;
        Some((pid, name, window))
    }

    fn tile_front(tile: Tile) -> Reply {
        let Some((pid, name, window)) = front_window() else {
            return failed("No window is in front to move.");
        };
        let Some(area) = free_area() else {
            return failed("Could not tell where the screen is.");
        };
        let before = mac::frame(&window).map(|(origin, size)| Rect {
            x: origin.x,
            y: origin.y,
            width: size.width,
            height: size.height,
        });

        if !set_frame(pid, &window, tiled(area, tile)) {
            return failed("The window did not move: its app does not let it.");
        }

        if let Some(frame) = before {
            journal().record(Entry::Moved { pid, frame });
        }

        done(format!(
            "Moved {}.",
            name.as_deref().unwrap_or("the window")
        ))
    }

    /// The free area of the screen under the pointer: without the menu bar
    /// and the Dock, from the main display's top left.
    fn free_area() -> Option<Rect> {
        run_on_main(|mtm| {
            let screens = NSScreen::screens(mtm);
            let main = screens.firstObject()?.frame();
            let pointer = NSEvent::mouseLocation();
            let under = screens
                .iter()
                .find(|screen| {
                    let frame = screen.frame();
                    pointer.x >= frame.origin.x
                        && pointer.x < frame.origin.x + frame.size.width
                        && pointer.y >= frame.origin.y
                        && pointer.y < frame.origin.y + frame.size.height
                })
                .or_else(|| screens.firstObject())?;
            let free = under.visibleFrame();
            Some(Rect {
                x: free.origin.x,
                y: main.size.height - (free.origin.y + free.size.height),
                width: free.size.width,
                height: free.size.height,
            })
        })
    }

    /// Moves `window` of app `pid` to `to`: position, size, then position
    /// again, since a size the screen cannot hold moves it. Apps that
    /// animate for VoiceOver are told not to while it moves.
    fn set_frame(pid: i32, window: &AXUIElement, to: Rect) -> bool {
        // SAFETY: making an element for a pid has no preconditions.
        let app = unsafe { AXUIElement::new_application(pid) };
        let enhanced = CFString::from_str("AXEnhancedUserInterface");
        let was_enhanced = attr(&app, "AXEnhancedUserInterface")
            .and_then(|value| value.downcast::<CFBoolean>().ok())
            .is_some_and(|value| value.as_bool());

        if was_enhanced {
            // SAFETY: the element, the name and the value are live CF objects.
            unsafe { app.set_attribute_value(&enhanced, CFBoolean::new(false)) };
        }

        let point = CGPoint::new(to.x, to.y);
        let size = CGSize::new(to.width, to.height);
        let moved = set_point(window, &point);
        let sized = set_size(window, &size);
        let moved = set_point(window, &point) || moved;

        if was_enhanced {
            // SAFETY: as above.
            unsafe { app.set_attribute_value(&enhanced, CFBoolean::new(true)) };
        }

        moved || sized
    }

    fn set_point(window: &AXUIElement, point: &CGPoint) -> bool {
        // SAFETY: the pointer is to a live `CGPoint`, the type named.
        let value = unsafe { AXValue::new(AXValueType::CGPoint, NonNull::from(point).cast()) };
        value.is_some_and(|value| set(window, "AXPosition", &value))
    }

    fn set_size(window: &AXUIElement, size: &CGSize) -> bool {
        // SAFETY: the pointer is to a live `CGSize`, the type named.
        let value = unsafe { AXValue::new(AXValueType::CGSize, NonNull::from(size).cast()) };
        value.is_some_and(|value| set(window, "AXSize", &value))
    }

    fn set(window: &AXUIElement, name: &str, value: &AXValue) -> bool {
        let name = CFString::from_str(name);
        // SAFETY: the element, the name and the value are live CF objects.
        unsafe { window.set_attribute_value(&name, value) == AXError::Success }
    }

    /// The title of the browser window in front, when a browser is.
    fn browser_title() -> Option<String> {
        let (_, name, window) = front_window()?;
        is_browser(name.as_deref()?).then(|| string_attr(&window, "AXTitle").unwrap_or_default())
    }

    fn full_screen() -> Reply {
        // A video site's own full screen fills the screen with the video.
        match browser_title() {
            Some(title) if video_in(&title, None) && !typing() => press("f"),
            _ => press("ctrl+cmd+f"),
        }
    }

    /// YouTube's keys, only while a YouTube page is in front and no field
    /// has the keyboard, so nothing is typed by mistake. Elsewhere the
    /// assistant takes it.
    fn video_step(video: Video) -> Reply {
        let Some(title) = browser_title() else {
            return failed("No browser is in front.");
        };

        if !video_in(&title, Some(video)) {
            return failed("No YouTube page is in front.");
        }

        if typing() {
            return failed("A text field has the keyboard.");
        }

        press(&video_key(video))
    }

    /// Whether a text field in the app in front has the keyboard.
    fn typing() -> bool {
        let Some((app, _)) = mac::front_app() else {
            return false;
        };
        let role = attr(&app, "AXFocusedUIElement")
            .and_then(as_element)
            .and_then(|field| string_attr(&field, "AXRole"))
            .unwrap_or_default();
        matches!(
            role.as_str(),
            "AXTextField" | "AXTextArea" | "AXComboBox" | "AXSearchField"
        )
    }

    /// Takes back the last task, step by step.
    fn rewind() -> Reply {
        let steps = journal().rewind();

        if steps.is_empty() {
            return failed("Nothing recent to undo.");
        }

        let mut did = Vec::new();

        for step in &steps {
            let ok = match step {
                Undo::ClosePage { url } => chrome::close_page(&chrome::osascript, url),
                Undo::UndoTyping { pid } => {
                    mac::bring_front(*pid, None);
                    matches!(press("cmd+z"), Reply::Done { .. })
                }
                Undo::MoveBack { pid, frame } => {
                    // SAFETY: making an element for a pid has no preconditions.
                    let app = unsafe { AXUIElement::new_application(*pid) };
                    attr(&app, "AXFocusedWindow")
                        .and_then(as_element)
                        .is_some_and(|window| set_frame(*pid, &window, *frame))
                }
                Undo::Reopen { app } => matches!(mac::open(app), Reply::Done { .. }),
                Undo::BringBack { pid } => {
                    let running =
                        NSRunningApplication::runningApplicationWithProcessIdentifier(*pid)
                            .is_some();
                    if running {
                        mac::bring_front(*pid, None);
                    }
                    running
                }
            };

            if ok && !did.contains(&step.label()) {
                did.push(step.label());
            }
        }

        match did.is_empty() {
            true => failed("Could not undo the last task."),
            false => done(format!("Undid it: {}.", did.join(", "))),
        }
    }
}

#[cfg(test)]
#[path = "../tests/desktop_instant.rs"]
mod tests;
