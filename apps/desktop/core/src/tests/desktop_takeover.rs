use super::*;

#[test]
fn a_click_a_key_or_a_scroll_takes_over_and_escape_does_not() {
    let mut takeover = Takeover::default();
    let now = Instant::now();

    assert!(takeover.input(Input::Click, Aim::Elsewhere, now, false));
    assert!(takeover.input(Input::Key, Aim::Elsewhere, now, false));
    assert!(takeover.input(Input::Scroll, Aim::Elsewhere, now, false));
    assert!(!takeover.input(Input::Escape, Aim::Elsewhere, now, false));
}

#[test]
fn only_several_quick_moves_take_over() {
    let mut takeover = Takeover::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);

    // A nudge, then another long after.
    assert!(!takeover.input(Input::Move, Aim::Elsewhere, at(0), false));
    assert!(!takeover.input(Input::Move, Aim::Elsewhere, at(100), false));
    assert!(!takeover.input(Input::Move, Aim::Elsewhere, at(600), false));
    assert!(!takeover.input(Input::Move, Aim::Elsewhere, at(700), false));
    // A third within the window.
    assert!(takeover.input(Input::Move, Aim::Elsewhere, at(800), false));
    // Counting starts over.
    assert!(!takeover.input(Input::Move, Aim::Elsewhere, at(810), false));
}

#[test]
fn input_right_after_thingys_own_event_does_not_take_over() {
    let mut takeover = Takeover::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);

    assert!(!takeover.input(Input::Key, Aim::Elsewhere, at(0), true));
    assert!(!takeover.input(Input::Click, Aim::Elsewhere, at(0), true));
    // Echoed moves do not count towards a deliberate move either.
    assert!(!takeover.input(Input::Move, Aim::Elsewhere, at(10), true));
    assert!(!takeover.input(Input::Move, Aim::Elsewhere, at(20), true));
    assert!(!takeover.input(Input::Move, Aim::Elsewhere, at(30), false));
    assert!(!takeover.input(Input::Move, Aim::Elsewhere, at(40), false));
    assert!(takeover.input(Input::Move, Aim::Elsewhere, at(50), false));
}

const BAR: Frame = Frame {
    x: 100.0,
    y: 100.0,
    width: 400.0,
    height: 60.0,
};

#[test]
fn input_aimed_at_thingys_windows_never_takes_over() {
    let mut takeover = Takeover::default();
    let now = Instant::now();
    let over_bar = (150.0, 120.0);
    let elsewhere = (900.0, 700.0);

    // A click, a scroll or a key while the bar has the keyboard is for Thingy.
    for input in [Input::Click, Input::Scroll] {
        let aimed = aim(input, false, over_bar, &[BAR]);
        assert_eq!(aimed, Aim::Thingy);
        assert!(!takeover.input(input, aimed, now, false));
    }
    let typed = aim(Input::Key, true, elsewhere, &[BAR]);
    assert_eq!(typed, Aim::Thingy);
    assert!(!takeover.input(Input::Key, typed, now, false));

    // The same elsewhere, with another app's window taking the keys, takes over.
    assert_eq!(aim(Input::Click, true, elsewhere, &[BAR]), Aim::Elsewhere);
    assert_eq!(aim(Input::Key, false, over_bar, &[BAR]), Aim::Elsewhere);
    assert!(takeover.input(Input::Click, Aim::Elsewhere, now, false));
}

#[test]
fn moves_over_thingys_windows_do_not_count_towards_a_deliberate_move() {
    let mut takeover = Takeover::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let over_bar = aim(Input::Move, false, (480.0, 159.0), &[BAR]);
    let past_bar = aim(Input::Move, false, (500.0, 160.0), &[BAR]);

    assert_eq!(over_bar, Aim::Thingy);
    assert_eq!(past_bar, Aim::Elsewhere);
    for ms in [0, 20, 40, 60] {
        assert!(!takeover.input(Input::Move, over_bar, at(ms), false));
    }
    // One move off the bar is still only a nudge; three are deliberate.
    assert!(!takeover.input(Input::Move, past_bar, at(80), false));
    assert!(!takeover.input(Input::Move, past_bar, at(100), false));
    assert!(takeover.input(Input::Move, past_bar, at(120), false));
}
