use super::*;

#[test]
fn two_presses_within_a_second_stop() {
    let start = Instant::now();
    let mut presses = Presses::default();
    assert!(!presses.press(start));
    assert!(presses.press(start + Duration::from_millis(400)));
}

#[test]
fn presses_too_far_apart_start_over() {
    let start = Instant::now();
    let mut presses = Presses::default();
    assert!(!presses.press(start));
    assert!(!presses.press(start + WINDOW + Duration::from_millis(1)));
    // The late one counts as a first press.
    assert!(presses.press(start + WINDOW + Duration::from_millis(500)));
}

#[test]
fn a_third_press_starts_a_new_pair() {
    let start = Instant::now();
    let mut presses = Presses::default();
    assert!(!presses.press(start));
    assert!(presses.press(start + Duration::from_millis(100)));
    assert!(!presses.press(start + Duration::from_millis(200)));
}
