use super::*;

#[test]
fn a_click_a_key_or_a_scroll_takes_over_and_escape_does_not() {
    let mut takeover = Takeover::default();
    let now = Instant::now();

    assert!(takeover.input(Input::Click, now, false));
    assert!(takeover.input(Input::Key, now, false));
    assert!(takeover.input(Input::Scroll, now, false));
    assert!(!takeover.input(Input::Escape, now, false));
}

#[test]
fn only_several_quick_moves_take_over() {
    let mut takeover = Takeover::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);

    // A nudge, then another long after.
    assert!(!takeover.input(Input::Move, at(0), false));
    assert!(!takeover.input(Input::Move, at(100), false));
    assert!(!takeover.input(Input::Move, at(600), false));
    assert!(!takeover.input(Input::Move, at(700), false));
    // A third within the window.
    assert!(takeover.input(Input::Move, at(800), false));
    // Counting starts over.
    assert!(!takeover.input(Input::Move, at(810), false));
}

#[test]
fn input_right_after_thingys_own_event_does_not_take_over() {
    let mut takeover = Takeover::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);

    assert!(!takeover.input(Input::Key, at(0), true));
    assert!(!takeover.input(Input::Click, at(0), true));
    // Echoed moves do not count towards a deliberate move either.
    assert!(!takeover.input(Input::Move, at(10), true));
    assert!(!takeover.input(Input::Move, at(20), true));
    assert!(!takeover.input(Input::Move, at(30), false));
    assert!(!takeover.input(Input::Move, at(40), false));
    assert!(takeover.input(Input::Move, at(50), false));
}
