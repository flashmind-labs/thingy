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
