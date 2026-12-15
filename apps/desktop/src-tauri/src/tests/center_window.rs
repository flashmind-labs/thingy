use super::*;

#[test]
fn a_page_hears_its_window_state_again_only_when_it_changes() {
    let told = OnScreen::default();

    assert!(told.record(LABEL, false));
    assert!(!told.record(LABEL, false));
    assert!(told.record(LABEL, true));
    assert!(told.record("other", true), "each window keeps its own");

    told.clear(LABEL);
    assert!(told.record(LABEL, true), "a closed window starts over");
}

#[test]
fn minimizing_and_restoring_reach_the_page_from_resizes_and_focus() {
    use tauri::{PhysicalPosition, PhysicalSize};

    let minimized = || false;
    let restored = || true;

    assert_eq!(
        shown_after(&WindowEvent::Resized(PhysicalSize::new(0, 0)), minimized),
        Some((false, Tell::Changed))
    );
    assert_eq!(
        shown_after(&WindowEvent::Moved(PhysicalPosition::new(0, 0)), restored),
        Some((true, Tell::Changed))
    );
    assert_eq!(
        shown_after(&WindowEvent::Focused(false), minimized),
        Some((false, Tell::Changed))
    );
    assert_eq!(
        shown_after(&WindowEvent::Focused(true), || panic!(
            "focus alone means it shows"
        )),
        Some((true, Tell::Always))
    );
    assert_eq!(shown_after(&WindowEvent::Destroyed, restored), None);
}

/// A 1440 by 900 screen with a 25 point menu bar, and one to its right.
const SCREENS: [Area; 2] = [
    Area {
        left: 0.0,
        top: 25.0,
        width: 1440.0,
        height: 875.0,
    },
    Area {
        left: 1440.0,
        top: 0.0,
        width: 1920.0,
        height: 1080.0,
    },
];

fn frame_at(x: f64, y: f64, width: f64, height: f64) -> Option<WindowFrame> {
    Some(WindowFrame {
        x,
        y,
        width,
        height,
    })
}

#[test]
fn a_saved_frame_on_a_screen_is_where_the_window_opens() {
    let main = frame_at(100.0, 80.0, 1100.0, 760.0);
    assert_eq!(restore(main, &SCREENS), main);

    let second = frame_at(1600.0, 100.0, 1200.0, 800.0);
    assert_eq!(restore(second, &SCREENS), second);

    // Across both screens, or mostly off one edge, it still opens there.
    let across = frame_at(1000.0, 100.0, 960.0, 720.0);
    assert_eq!(restore(across, &SCREENS), across);
    let mostly_off = frame_at(-800.0, 100.0, 960.0, 720.0);
    assert_eq!(restore(mostly_off, &SCREENS), mostly_off);
}

#[test]
fn without_a_usable_saved_frame_the_window_opens_at_the_default() {
    assert_eq!(restore(None, &SCREENS), None);

    // On a screen that is no longer connected.
    assert_eq!(
        restore(frame_at(4000.0, 100.0, 960.0, 720.0), &SCREENS),
        None
    );
    assert_eq!(
        restore(frame_at(100.0, -2000.0, 960.0, 720.0), &SCREENS),
        None
    );
    // Only a sliver on any screen.
    assert_eq!(
        restore(frame_at(-930.0, 100.0, 960.0, 720.0), &SCREENS),
        None
    );
    // No screens at all.
    assert_eq!(restore(frame_at(100.0, 80.0, 960.0, 720.0), &[]), None);

    // Smaller than the window may be.
    assert_eq!(restore(frame_at(100.0, 80.0, 700.0, 720.0), &SCREENS), None);
    assert_eq!(restore(frame_at(100.0, 80.0, 960.0, 500.0), &SCREENS), None);

    // A hand-edited file that does not add up.
    assert_eq!(
        restore(frame_at(f64::NAN, 80.0, 960.0, 720.0), &SCREENS),
        None
    );
    assert_eq!(
        restore(frame_at(100.0, 80.0, f64::INFINITY, 720.0), &SCREENS),
        None
    );
}
