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
