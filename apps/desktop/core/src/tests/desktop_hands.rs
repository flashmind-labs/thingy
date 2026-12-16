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
fn thingys_window_behind_the_app_does_not_cover_a_click() {
    let (screen, windows) = live_over_chrome();
    let blockers = blockers(&windows, OWN, Some(20), &[5], Some(screen));

    // A post's picture in Chrome, over where the main window sits behind it.
    assert!(!covers(&blockers, 1000.0, 800.0));
}

#[test]
fn the_ring_that_lets_clicks_through_covers_nothing() {
    let (screen, windows) = live_over_chrome();

    // Known by its number, though its frame is not quite the screen's.
    assert!(!covers(
        &blockers(&windows, OWN, Some(20), &[5], Some(screen)),
        700.0,
        900.0
    ));
    // Unknown and not the screen's size, it would cover everything.
    assert!(covers(
        &blockers(&windows, OWN, Some(20), &[], Some(screen)),
        700.0,
        900.0
    ));

    // Unknown but as large as the screen, it lets clicks through too.
    let full = [window(OWN, 5, screen), windows[2]];
    assert!(!covers(
        &blockers(&full, OWN, Some(20), &[], Some(screen)),
        700.0,
        900.0
    ));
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
fn a_covered_element_is_clicked_where_it_is_free() {
    let avatar = window(OWN, 6, rect(1300.0, 0.0, 400.0, 120.0));
    let button = rect(1280.0, 100.0, 80.0, 40.0);

    let (x, y) = free_point(button, &[avatar]).expect("part of the button is free");
    assert!(button.holds(x, y) && !avatar.frame.holds(x, y));
    assert_eq!(free_point(button, &[]), Some((1320.0, 120.0)));

    let hidden = rect(1400.0, 20.0, 60.0, 30.0);
    assert_eq!(free_point(hidden, &[avatar]), None);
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
fn an_event_for_an_app_names_its_window_there_else_its_frontmost() {
    let front = window(7, 20, rect(0.0, 0.0, 600.0, 400.0));
    let back = window(7, 21, rect(500.0, 300.0, 600.0, 400.0));
    let other = window(9, 30, rect(0.0, 0.0, 2000.0, 2000.0));
    let windows = [other, front, back];

    assert_eq!(window_of(&windows, 7, 100.0, 100.0), Some(20));
    assert_eq!(window_of(&windows, 7, 1000.0, 600.0), Some(21));
    assert_eq!(window_of(&windows, 7, 1900.0, 1900.0), Some(20));
    assert_eq!(window_of(&windows, 8, 100.0, 100.0), None);
}

#[test]
fn the_frontmost_app_is_worked_on_when_it_is_not_thingy() {
    assert_eq!(working_pid(Some(42), &[7, 42], 9), Some(42));
}

#[test]
fn thingy_in_front_gives_way_to_the_window_behind_it() {
    assert_eq!(working_pid(Some(9), &[9, 9, 31, 42], 9), Some(31));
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
fn a_whole_value_adds_the_text_and_drops_an_empty_line() {
    assert_eq!(with_typed("hello ", "world"), "hello world");
    assert_eq!(with_typed("\n", "hi"), "hi");
    assert_eq!(with_typed("\n", "\nhi"), "\n\nhi");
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
fn a_posted_click_that_only_changed_the_glance_did_not_land() {
    // A hover highlight moves frames in the page, not what a click changes.
    assert!(!Change::Glance.posted_landed());
    assert!(!Change::Nothing.posted_landed());
    assert!(Change::Marks.posted_landed());

    // A real click or a press counts any change.
    assert!(Change::Glance.any());
    assert!(!Change::Nothing.any());
}

#[test]
fn text_in_a_web_page_gets_a_real_click_first() {
    assert!(real_click_first(Some("AXStaticText"), true));
    assert!(!real_click_first(Some("AXStaticText"), false));
    assert!(!real_click_first(Some("AXLink"), true));
    assert!(!real_click_first(None, true));
}

#[test]
fn an_app_behind_thingys_bar_comes_to_the_front_before_acting() {
    // The bar in front: keys would go to it.
    assert!(needs_front(Some(9), 42, 9));
    assert!(needs_front(None, 42, 9));
    assert!(needs_front(Some(31), 42, 9));
}

#[test]
fn an_app_in_front_already_or_thingy_is_not_brought_forward() {
    assert!(!needs_front(Some(42), 42, 9));
    assert!(!needs_front(Some(42), 9, 9));
    assert!(!needs_front(Some(42), 0, 9));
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

#[test]
fn a_native_field_takes_text_through_accessibility_first() {
    assert_eq!(
        typing_ways(false, false, "hello"),
        [Way::Accessibility, Way::PostedKeys, Way::RealKeys]
    );
}

#[test]
fn an_address_bar_or_a_line_break_gets_keys_only() {
    let keys = [Way::RealKeys, Way::PostedKeys];
    assert_eq!(typing_ways(false, true, "https://x.com"), keys);
    assert_eq!(typing_ways(true, false, "one\ntwo"), keys);
    assert_eq!(typing_ways(false, false, "one\ntwo"), keys);
}
