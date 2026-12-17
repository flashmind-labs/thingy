use super::*;

#[test]
fn two_presses_within_a_second_stop() {
    let start = Instant::now();
    let mut presses = Presses::default();
    assert!(!presses.press(start, Chord::Plain));
    assert!(presses.press(start + Duration::from_millis(400), Chord::Plain));
}

#[test]
fn presses_too_far_apart_start_over() {
    let start = Instant::now();
    let mut presses = Presses::default();
    assert!(!presses.press(start, Chord::Plain));
    assert!(!presses.press(start + WINDOW + Duration::from_millis(1), Chord::Plain));
    // The late one counts as a first press.
    assert!(presses.press(start + WINDOW + Duration::from_millis(500), Chord::Plain));
}

#[test]
fn a_third_press_starts_a_new_pair() {
    let start = Instant::now();
    let mut presses = Presses::default();
    assert!(!presses.press(start, Chord::Plain));
    assert!(presses.press(start + Duration::from_millis(100), Chord::Plain));
    assert!(!presses.press(start + Duration::from_millis(200), Chord::Plain));
}

#[test]
fn option_escape_stops_at_once() {
    let start = Instant::now();
    let mut presses = Presses::default();
    assert!(presses.press(start, Chord::Option));
    // It starts no pair: a plain Escape after it is a first press.
    assert!(!presses.press(start + Duration::from_millis(100), Chord::Plain));
}

#[test]
fn option_escape_after_one_escape_stops_and_forgets_it() {
    let start = Instant::now();
    let mut presses = Presses::default();
    assert!(!presses.press(start, Chord::Plain));
    assert!(presses.press(start + Duration::from_millis(100), Chord::Option));
    assert!(!presses.press(start + Duration::from_millis(200), Chord::Plain));
}
