use super::*;

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn a_click_under_thingys_pill_is_covered() {
    let screen = rect(0.0, 0.0, 1440.0, 900.0);
    let pill = rect(560.0, 30.0, 320.0, 60.0);
    assert!(covers(&[pill], Some(screen), 600.0, 50.0));
    assert!(!covers(&[pill], Some(screen), 600.0, 200.0));
}

#[test]
fn the_overlay_that_lets_clicks_through_covers_nothing() {
    let screen = rect(0.0, 0.0, 1440.0, 900.0);
    assert!(!covers(&[screen], Some(screen), 600.0, 50.0));
    assert!(covers(&[screen], None, 600.0, 50.0));
}

fn window(pid: i32, number: i64, frame: Rect) -> AppWindow {
    AppWindow { pid, number, frame }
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
