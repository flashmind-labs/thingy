use super::*;

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn window(pid: i32, number: i64, frame: Rect) -> AppWindow {
    AppWindow { pid, number, frame }
}

const OWN: i32 = 1;
const CHROME: i32 = 7;

/// Live mode over Chrome, frontmost first: the overlay's ring over the
/// whole screen, the docked avatar, Chrome, and Thingy's main window
/// behind Chrome.
fn live_over_chrome() -> (Rect, [AppWindow; 4]) {
    let screen = rect(0.0, 0.0, 3008.0, 1692.0);
    let ring = window(OWN, 5, rect(0.0, 0.0, 3008.0, 1680.0));
    let avatar = window(OWN, 6, rect(1300.0, 0.0, 400.0, 120.0));
    let chrome = window(CHROME, 20, rect(0.0, 30.0, 1504.0, 1662.0));
    let main = window(OWN, 8, rect(869.0, 297.0, 1270.0, 1012.0));
    (screen, [ring, avatar, chrome, main])
}

#[test]
fn thingys_window_in_front_that_takes_clicks_covers_them() {
    let (screen, windows) = live_over_chrome();
    let blockers = blockers(&windows, OWN, Some(20), &[5], Some(screen));

    assert!(covers(&blockers, 1400.0, 60.0));
    assert!(!covers(&blockers, 1400.0, 200.0));
    // Without the app's window known, every one of Thingy's counts.
    let any = super::blockers(&windows, OWN, None, &[5], Some(screen));
    assert!(covers(&any, 1000.0, 800.0));
}

#[test]
fn a_click_on_a_point_never_presses_a_large_parent() {
    let icon = rect(700.0, 900.0, 18.0, 18.0);
    let like = rect(690.0, 890.0, 60.0, 38.0);
    let picture = rect(560.0, 400.0, 600.0, 340.0);
    let post = rect(540.0, 300.0, 640.0, 680.0);

    assert!(may_press_parent(Some(icon), Some(like)));
    assert!(!may_press_parent(Some(icon), Some(post)));
    assert!(!may_press_parent(Some(picture), Some(post)));
    // A link barely larger than the picture it holds.
    assert!(may_press_parent(
        Some(picture),
        Some(rect(556.0, 396.0, 608.0, 348.0))
    ));
    assert!(!may_press_parent(Some(icon), None));
}

#[test]
fn a_click_goes_to_the_frontmost_window_there_that_is_not_thingys() {
    let pill = window(1, 10, rect(500.0, 0.0, 200.0, 100.0));
    let chrome = window(7, 20, rect(0.0, 0.0, 1200.0, 800.0));
    let notes = window(9, 30, rect(800.0, 600.0, 400.0, 300.0));
    let windows = [pill, chrome, notes];

    assert_eq!(window_at(&windows, 1, 600.0, 50.0), Some(chrome));
    assert_eq!(window_at(&windows, 1, 1100.0, 850.0), Some(notes));
    assert_eq!(window_at(&windows, 1, 1500.0, 50.0), None);
}

#[test]
fn thingy_alone_is_never_worked_on() {
    assert_eq!(working_pid(Some(9), &[9], 9), None);
    assert_eq!(working_pid(None, &[0, 9], 9), None);
}

#[test]
fn typing_counts_as_landed_only_when_the_field_shows_it() {
    assert!(typed("hello", "", "hello"));
    assert!(typed("world", "hello ", "hello world"));
    // Web editors write an empty field as a line break and spaces as NBSP.
    assert!(typed("a b", "\n", "a\u{a0}b\n"));
    assert!(!typed("hello", "", ""));
    assert!(!typed("hello", "hello", "hello"));
    // Already there once: it must be there twice.
    assert!(!typed("ok", "ok", "ok "));
    assert!(typed("ok", "ok", "okok"));
    assert!(!typed("", "a", "ab"));
}

#[test]
fn keys_that_went_nowhere_may_be_typed_another_way() {
    assert_eq!(
        landing("https://x.com", "", "https://x.com"),
        Landing::Landed
    );
    // The address bar of a new tab stayed empty: try another way.
    assert_eq!(landing("https://x.com", "", ""), Landing::Nothing);
    // Half of it went in: typing again would double it.
    assert_eq!(landing("https://x.com", "", "https://"), Landing::Other);
}

#[test]
fn a_web_form_field_gets_real_keys_before_a_value_set_through_accessibility() {
    // A React input shows a value set through accessibility without
    // taking it as typed.
    assert_eq!(
        typing_ways(true, false, "1 Main Street"),
        [Way::RealKeys, Way::PostedKeys, Way::Accessibility]
    );
}
