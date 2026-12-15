use super::*;

#[test]
fn a_click_a_key_or_a_scroll_takes_over_and_escape_does_not() {
    let mut takeover = Takeover::default();
    let now = Instant::now();

    assert!(takeover.input(Input::Click, now));
    assert!(takeover.input(Input::Key, now));
    assert!(takeover.input(Input::Scroll, now));
    assert!(!takeover.input(Input::Escape, now));
}

#[test]
fn only_several_quick_moves_take_over() {
    let mut takeover = Takeover::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);

    // A nudge, then another long after.
    assert!(!takeover.input(Input::Move, at(0)));
    assert!(!takeover.input(Input::Move, at(100)));
    assert!(!takeover.input(Input::Move, at(600)));
    assert!(!takeover.input(Input::Move, at(700)));
    // A third within the window.
    assert!(takeover.input(Input::Move, at(800)));
    // Counting starts over.
    assert!(!takeover.input(Input::Move, at(810)));
}
