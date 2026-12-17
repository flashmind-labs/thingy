use super::*;

/// Option up with no key or click for as long as the clock goes back.
const UP: Input = Input::OptionUp {
    since_press: Duration::MAX,
};

fn ms(base: Instant, n: u64) -> Instant {
    base + Duration::from_millis(n)
}

fn up_after_press(ms: u64) -> Input {
    Input::OptionUp {
        since_press: Duration::from_millis(ms),
    }
}

/// Taps at each start time, 60 ms long.
fn taps(t: &mut Taps, base: Instant, starts: &[u64]) -> Vec<TapStep> {
    starts
        .iter()
        .map(|&at| {
            t.on_event(Input::OptionDown, ms(base, at));
            t.on_event(UP, ms(base, at + 60))
        })
        .collect()
}

#[test]
fn two_quick_taps_open_the_bar_at_once() {
    let t = Instant::now();
    let mut tap = Taps::default();
    assert_eq!(
        taps(&mut tap, t, &[0, 200]),
        vec![TapStep::Nothing, TapStep::Two]
    );
}

#[test]
fn a_third_quick_tap_is_three_and_a_fourth_starts_over() {
    let t = Instant::now();
    let mut tap = Taps::default();
    assert_eq!(
        taps(&mut tap, t, &[0, 200, 400, 600, 800, 1000]),
        vec![
            TapStep::Nothing,
            TapStep::Two,
            TapStep::Three,
            TapStep::Nothing,
            TapStep::Two,
            TapStep::Three,
        ]
    );
}

#[test]
fn a_third_tap_at_the_edge_of_the_gap_still_counts() {
    let t = Instant::now();
    let mut tap = Taps::default();
    taps(&mut tap, t, &[0, 200]);
    // The second tap came up at 260.
    let down = ms(t, 260) + WINDOW;
    tap.on_event(Input::OptionDown, down);
    assert_eq!(tap.on_event(UP, down + TAP), TapStep::Three);
}

#[test]
fn a_late_third_tap_starts_a_run_of_its_own() {
    let t = Instant::now();
    let mut tap = Taps::default();
    taps(&mut tap, t, &[0, 200]);
    let down = ms(t, 261) + WINDOW;
    tap.on_event(Input::OptionDown, down);
    assert_eq!(tap.on_event(UP, down + TAP), TapStep::Nothing);
    // It counts as the first of a new run.
    assert_eq!(taps(&mut tap, t, &[900]), vec![TapStep::Two]);
}

#[test]
fn a_long_third_press_is_not_a_third_tap() {
    let t = Instant::now();
    let mut tap = Taps::default();
    taps(&mut tap, t, &[0, 200]);
    tap.on_event(Input::OptionDown, ms(t, 400));
    assert_eq!(
        tap.on_event(UP, ms(t, 400) + TAP + Duration::from_millis(1)),
        TapStep::Nothing
    );
    // The run is gone: the next tap is a first one.
    assert_eq!(taps(&mut tap, t, &[800]), vec![TapStep::Nothing]);
}

#[test]
fn a_key_or_modifier_before_the_third_tap_resets() {
    let t = Instant::now();
    let mut tap = Taps::default();
    taps(&mut tap, t, &[0, 200]);
    // Command went down after the double tap.
    tap.on_event(Input::Other, ms(t, 300));
    assert_eq!(taps(&mut tap, t, &[400]), vec![TapStep::Nothing]);

    let mut tap = Taps::default();
    taps(&mut tap, t, &[0, 200]);
    tap.on_event(Input::OptionDown, ms(t, 400));
    // Option-e typed a character during the third press.
    assert_eq!(
        tap.on_event(up_after_press(20), ms(t, 460)),
        TapStep::Nothing
    );

    let mut tap = Taps::default();
    taps(&mut tap, t, &[0, 200]);
    tap.on_event(Input::OptionDown, ms(t, 400));
    // A key went down at 330, between the second and third taps.
    assert_eq!(
        tap.on_event(up_after_press(130), ms(t, 460)),
        TapStep::Nothing
    );
}

#[test]
fn three_taps_never_start_live_mode() {
    assert_eq!(on_three(on_two(Voice::Off, Bar::Hidden)), Three::Nothing);
    assert_eq!(on_three(on_two(Voice::Off, Bar::Open)), Three::Nothing);
    assert_eq!(on_three(on_two(Voice::Off, Bar::Focused)), Three::Nothing);
    // Two taps brought the bar back over the orb; the third leaves live mode.
    assert_eq!(on_three(on_two(Voice::Live, Bar::Hidden)), Three::Leave);
}

#[test]
fn three_taps_leave_live_mode() {
    // Over the orb two taps bring the bar back and the third leaves.
    assert_eq!(on_three(on_two(Voice::Live, Bar::Hidden)), Three::Leave);
    // In the bar two taps already left; the third must not start it again.
    assert_eq!(on_three(on_two(Voice::Live, Bar::Open)), Three::Nothing);
    assert_eq!(on_three(on_two(Voice::Live, Bar::Focused)), Three::Nothing);
    assert_eq!(on_three(on_two(Voice::Note, Bar::Hidden)), Three::Nothing);
}

#[test]
fn a_key_between_taps_resets() {
    let t = Instant::now();
    let mut tap = Taps::default();
    taps(&mut tap, t, &[0]);
    tap.on_event(Input::Other, ms(t, 100));
    assert_eq!(taps(&mut tap, t, &[150]), vec![TapStep::Nothing]);
}

#[test]
fn slow_taps_and_long_holds_do_not_count() {
    let t = Instant::now();
    let mut tap = Taps::default();
    assert_eq!(
        taps(&mut tap, t, &[0, 500]),
        vec![TapStep::Nothing, TapStep::Nothing]
    );

    let mut tap = Taps::default();
    taps(&mut tap, t, &[0]);
    tap.on_event(Input::OptionDown, ms(t, 100));
    assert_eq!(tap.on_event(UP, ms(t, 900)), TapStep::Nothing);
}

#[test]
fn option_typing_a_character_twice_does_not_count() {
    // Option-2 then Option-2 again, as when typing "@@" on a Spanish
    // keyboard: each key went down while Option was held.
    let t = Instant::now();
    let mut tap = Taps::default();
    tap.on_event(Input::OptionDown, t);
    assert_eq!(
        tap.on_event(up_after_press(30), ms(t, 80)),
        TapStep::Nothing
    );
    tap.on_event(Input::OptionDown, ms(t, 150));
    assert_eq!(
        tap.on_event(up_after_press(30), ms(t, 230)),
        TapStep::Nothing
    );
}

#[test]
fn a_plain_key_between_taps_resets() {
    let t = Instant::now();
    let mut tap = Taps::default();
    taps(&mut tap, t, &[0]);
    tap.on_event(Input::OptionDown, ms(t, 200));
    // A key went down at 120, after the first tap and before the second.
    assert_eq!(
        tap.on_event(up_after_press(130), ms(t, 250)),
        TapStep::Nothing
    );
}

#[test]
fn holding_option_records_and_letting_go_sends() {
    let t = Instant::now();
    let mut hold = Hold::default();
    let HoldStep::Wait(press) = hold.on_event(Input::OptionDown, t) else {
        panic!("a press should wait for the timer");
    };
    assert_eq!(
        hold.on_timer(press, Duration::MAX, ms(t, 400)),
        HoldStep::Start
    );
    assert_eq!(
        hold.on_event(up_after_press(5000), ms(t, 2000)),
        HoldStep::Send
    );
}

#[test]
fn a_short_press_records_nothing() {
    let t = Instant::now();
    let mut hold = Hold::default();
    let HoldStep::Wait(press) = hold.on_event(Input::OptionDown, t) else {
        panic!("a press should wait for the timer");
    };
    // A short press is a tap instead.
    assert_eq!(hold.on_event(UP, ms(t, 100)), HoldStep::Tap(press));
    assert_eq!(
        hold.on_timer(press, Duration::MAX, ms(t, 400)),
        HoldStep::Nothing
    );
}

#[test]
fn a_late_timer_from_an_earlier_press_does_nothing() {
    let t = Instant::now();
    let mut hold = Hold::default();
    let HoldStep::Wait(first) = hold.on_event(Input::OptionDown, t) else {
        panic!("a press should wait for the timer");
    };
    hold.on_event(UP, ms(t, 100));
    hold.on_event(Input::OptionDown, ms(t, 300));
    assert_eq!(
        hold.on_timer(first, Duration::MAX, ms(t, 400)),
        HoldStep::Nothing
    );
}

#[test]
fn a_key_or_modifier_during_a_recording_cancels_it() {
    let t = Instant::now();
    let mut hold = Hold::default();
    let HoldStep::Wait(press) = hold.on_event(Input::OptionDown, t) else {
        panic!("a press should wait for the timer");
    };
    hold.on_timer(press, Duration::MAX, ms(t, 400));
    // A key went down at 900, during the recording.
    assert_eq!(
        hold.on_event(up_after_press(100), ms(t, 1000)),
        HoldStep::Cancel
    );

    let HoldStep::Wait(press) = hold.on_event(Input::OptionDown, ms(t, 2000)) else {
        panic!("a press should wait for the timer");
    };
    hold.on_timer(press, Duration::MAX, ms(t, 2400));
    assert_eq!(hold.on_event(Input::Other, ms(t, 2500)), HoldStep::Cancel);
    assert_eq!(hold.on_event(UP, ms(t, 2600)), HoldStep::Nothing);
}

#[test]
fn a_hold_is_not_a_tap_in_a_run() {
    let t = Instant::now();
    let mut tap = Taps::default();
    taps(&mut tap, t, &[0]);
    tap.on_event(Input::OptionDown, ms(t, 150));
    assert_eq!(tap.on_event(UP, ms(t, 150) + HOLD), TapStep::Nothing);
}

#[test]
fn a_key_before_the_first_tap_does_not_stop_the_run() {
    let t = ms(Instant::now(), 1000);
    let mut tap = Taps::default();
    tap.on_event(Input::OptionDown, t);
    tap.on_event(up_after_press(100), ms(t, 50));
    tap.on_event(Input::OptionDown, ms(t, 150));
    assert_eq!(tap.on_event(up_after_press(300), ms(t, 200)), TapStep::Two);
}

fn tap(hold: &mut Hold, at: Instant) -> HoldStep {
    hold.on_event(Input::OptionDown, at);
    hold.on_event(UP, at + Duration::from_millis(80))
}

#[test]
fn a_lone_tap_is_single_and_holds_still_work_after() {
    let t = ms(Instant::now(), 1000);
    let mut hold = Hold::default();
    let HoldStep::Tap(press) = tap(&mut hold, t) else {
        panic!("a tap should wait for a second one");
    };
    assert_eq!(
        hold.on_tap_timer(press, Duration::MAX, ms(t, 400)),
        HoldStep::Single
    );
    // The timer fires once.
    assert_eq!(
        hold.on_tap_timer(press, Duration::MAX, ms(t, 450)),
        HoldStep::Nothing
    );
    let HoldStep::Wait(press) = hold.on_event(Input::OptionDown, ms(t, 2000)) else {
        panic!("a press should wait for the timer");
    };
    assert_eq!(
        hold.on_timer(press, Duration::MAX, ms(t, 2400)),
        HoldStep::Start
    );
    assert_eq!(hold.on_event(UP, ms(t, 3000)), HoldStep::Send);
    let HoldStep::Tap(press) = tap(&mut hold, ms(t, 4000)) else {
        panic!("a tap should wait for a second one");
    };
    assert_eq!(
        hold.on_tap_timer(press, Duration::MAX, ms(t, 4400)),
        HoldStep::Single
    );
}

#[test]
fn a_double_tap_is_not_single() {
    let t = ms(Instant::now(), 1000);
    let mut hold = Hold::default();
    let HoldStep::Tap(first) = tap(&mut hold, t) else {
        panic!("a tap should wait for a second one");
    };
    tap(&mut hold, ms(t, 200));
    assert_eq!(
        hold.on_tap_timer(first, Duration::MAX, ms(t, 400)),
        HoldStep::Nothing
    );
}

#[test]
fn a_slow_tap_after_a_double_tap_is_single() {
    let t = ms(Instant::now(), 1000);
    let mut hold = Hold::default();
    let mut taps = Taps::default();
    for at in [0, 200] {
        taps.on_event(Input::OptionDown, ms(t, at));
        taps.on_event(UP, ms(t, at + 80));
        tap(&mut hold, ms(t, at));
    }
    taps.on_event(Input::OptionDown, ms(t, 800));
    assert_eq!(taps.on_event(UP, ms(t, 880)), TapStep::Nothing);
    let HoldStep::Tap(third) = tap(&mut hold, ms(t, 800)) else {
        panic!("a slow third tap should be a tap of its own");
    };
    assert_eq!(
        hold.on_tap_timer(third, Duration::MAX, ms(t, 1200)),
        HoldStep::Single
    );
}

#[test]
fn a_tap_that_typed_is_not_single() {
    let t = ms(Instant::now(), 1000);
    let mut hold = Hold::default();
    // A key went down 100 ms before the timer, after the tap.
    let HoldStep::Tap(press) = tap(&mut hold, t) else {
        panic!("a tap should wait for a second one");
    };
    assert_eq!(
        hold.on_tap_timer(press, Duration::from_millis(100), ms(t, 400)),
        HoldStep::Nothing
    );
    // Option used to type a character is not a tap.
    hold.on_event(Input::OptionDown, ms(t, 2000));
    assert_eq!(
        hold.on_event(up_after_press(30), ms(t, 2080)),
        HoldStep::Nothing
    );
}

#[test]
fn option_held_to_type_or_jump_words_is_not_a_hold() {
    let t = ms(Instant::now(), 1000);
    let mut hold = Hold::default();
    let HoldStep::Wait(press) = hold.on_event(Input::OptionDown, t) else {
        panic!("a press should wait for the timer");
    };
    // A key went down 100 ms after Option, 300 ms before the timer.
    assert_eq!(
        hold.on_timer(press, Duration::from_millis(300), ms(t, 400)),
        HoldStep::Nothing
    );
    assert_eq!(
        hold.on_event(up_after_press(50), ms(t, 600)),
        HoldStep::Nothing
    );
}

#[test]
fn option_held_outside_live_mode_records_a_voice_note_only_in_the_focused_bar() {
    assert_eq!(on_held(Voice::Off, Bar::Focused), Act::RecordNote);
    assert_eq!(on_held(Voice::Off, Bar::Open), Act::Nothing);
    assert_eq!(on_held(Voice::Off, Bar::Hidden), Act::Nothing);
}

#[test]
fn a_lone_tap_never_starts_listening() {
    assert_eq!(on_single(Voice::Off), Act::Nothing);
}

#[test]
fn live_mode_takes_taps_and_holds_with_the_bar_hidden() {
    assert_eq!(on_single(Voice::Live), Act::Live);
    assert_eq!(on_held(Voice::Live, Bar::Hidden), Act::Live);
    // Live mode keeps the hold in the bar too: it never records a note.
    assert_eq!(on_held(Voice::Live, Bar::Focused), Act::Live);
}

#[test]
fn a_voice_note_never_starts_listening() {
    assert_eq!(on_single(Voice::Note), Act::EndNote);
    assert_eq!(on_held(Voice::Note, Bar::Focused), Act::Nothing);
    assert_eq!(on_held(Voice::Note, Bar::Hidden), Act::Nothing);
}

#[test]
fn two_taps_toggle_the_bar_and_never_start_live_mode() {
    assert_eq!(on_two(Voice::Off, Bar::Hidden), Two::Toggle);
    assert_eq!(on_two(Voice::Off, Bar::Open), Two::Toggle);
    assert_eq!(on_two(Voice::Off, Bar::Focused), Two::Toggle);
    assert_eq!(on_two(Voice::Live, Bar::Hidden), Two::ShowBar);
    assert_eq!(on_two(Voice::Live, Bar::Focused), Two::Leave);
    assert_eq!(on_two(Voice::Live, Bar::Open), Two::Leave);
    assert_eq!(on_two(Voice::Note, Bar::Hidden), Two::Leave);
}

#[test]
fn a_hold_outlasts_any_tap() {
    assert!(HOLD > TAP);
}

#[test]
fn neither_tap_of_a_double_tap_talks() {
    let t = ms(Instant::now(), 1000);
    let mut hold = Hold::default();
    let HoldStep::Wait(first) = hold.on_event(Input::OptionDown, t) else {
        panic!("a press should wait for the timer");
    };
    hold.on_event(UP, ms(t, 80));
    let HoldStep::Wait(second) = hold.on_event(Input::OptionDown, ms(t, 200)) else {
        panic!("a press should wait for the timer");
    };
    // The second tap is let go before its timer, the longest a tap may be.
    hold.on_event(UP, ms(t, 200) + TAP);
    assert_eq!(
        hold.on_timer(first, Duration::MAX, t + HOLD),
        HoldStep::Nothing
    );
    assert_eq!(
        hold.on_timer(second, Duration::MAX, ms(t, 200) + HOLD),
        HoldStep::Nothing
    );
}

#[test]
fn a_hold_just_past_the_threshold_talks_and_sends() {
    let t = ms(Instant::now(), 1000);
    let mut hold = Hold::default();
    let HoldStep::Wait(press) = hold.on_event(Input::OptionDown, t) else {
        panic!("a press should wait for the timer");
    };
    assert_eq!(
        hold.on_timer(press, Duration::MAX, t + HOLD),
        HoldStep::Start
    );
    assert_eq!(
        hold.on_event(UP, t + HOLD + Duration::from_millis(10)),
        HoldStep::Send
    );
}

#[test]
fn a_press_longer_than_a_tap_and_shorter_than_a_hold_does_nothing() {
    let t = ms(Instant::now(), 1000);
    let mut hold = Hold::default();
    let mut taps = Taps::default();
    let HoldStep::Wait(press) = hold.on_event(Input::OptionDown, t) else {
        panic!("a press should wait for the timer");
    };
    taps.on_event(Input::OptionDown, t);
    let up = t + TAP + Duration::from_millis(10);
    assert_eq!(hold.on_event(UP, up), HoldStep::Nothing);
    assert_eq!(taps.on_event(UP, up), TapStep::Nothing);
    assert_eq!(
        hold.on_timer(press, Duration::MAX, t + HOLD),
        HoldStep::Nothing
    );
}

#[test]
fn option_with_another_key_never_talks() {
    let t = ms(Instant::now(), 1000);
    let mut hold = Hold::default();
    let HoldStep::Wait(press) = hold.on_event(Input::OptionDown, t) else {
        panic!("a press should wait for the timer");
    };
    // Command went down with Option held.
    assert_eq!(hold.on_event(Input::Other, ms(t, 100)), HoldStep::Nothing);
    assert_eq!(
        hold.on_timer(press, Duration::MAX, t + HOLD),
        HoldStep::Nothing
    );
}

#[test]
fn a_hold_is_not_a_tap() {
    let t = ms(Instant::now(), 1000);
    let mut hold = Hold::default();
    let HoldStep::Wait(_) = hold.on_event(Input::OptionDown, t) else {
        panic!("a press should wait for the timer");
    };
    assert_eq!(hold.on_event(UP, ms(t, 900)), HoldStep::Nothing);
}

#[test]
fn a_click_on_the_avatar_opens_the_bar_and_a_double_click_starts_live_mode() {
    let click = |clicks, bar| Clicked { clicks, bar };
    let single = click(Clicks::Single, false);
    let double = click(Clicks::Double, false);

    assert_eq!(on_click(Voice::Off, true, single), Click::OpenBar);
    assert_eq!(on_click(Voice::Off, false, single), Click::OpenBar);
    // A click with the bar up closes it.
    assert_eq!(
        on_click(Voice::Off, true, click(Clicks::Single, true)),
        Click::CloseBar
    );
    // The second click starts live mode, whatever the first did to the bar.
    assert_eq!(on_click(Voice::Off, true, double), Click::StartLive);
    assert_eq!(
        on_click(Voice::Off, true, click(Clicks::Double, true)),
        Click::StartLive
    );
    // Without a server the bar the first click opened stays.
    assert_eq!(on_click(Voice::Off, false, double), Click::Ignore);
}

#[test]
fn in_live_mode_every_click_on_the_avatar_is_a_tap() {
    for clicks in [Clicks::Single, Clicks::Double] {
        for bar in [false, true] {
            let clicked = Clicked { clicks, bar };
            assert_eq!(on_click(Voice::Live, true, clicked), Click::Tap);
            assert_eq!(on_click(Voice::Live, false, clicked), Click::Tap);
            assert_eq!(on_click(Voice::Note, true, clicked), Click::EndNote);
        }
    }
}

#[test]
fn a_press_thingy_posted_is_not_the_users() {
    let ms = Duration::from_millis;
    // Thingy clicked 10 ms ago, and that is the last press: not the user's.
    assert_eq!(user_since_press(ms(12), Some(ms(10))), Duration::MAX);
    // The user pressed after Thingy did.
    assert_eq!(user_since_press(ms(5), Some(ms(400))), ms(5));
    // Thingy never posted anything.
    assert_eq!(user_since_press(ms(5), None), ms(5));
}

#[test]
fn a_hold_is_sent_when_only_thingy_pressed_during_it() {
    let t = Instant::now();
    let mut hold = Hold::default();
    let press = match hold.on_event(Input::OptionDown, t) {
        HoldStep::Wait(press) => press,
        other => panic!("expected a wait, got {other:?}"),
    };
    assert_eq!(
        hold.on_timer(press, Duration::MAX, ms(t, 300)),
        HoldStep::Start
    );
    // Thingy clicked on the Mac 1 s before the key came up.
    let since = user_since_press(
        Duration::from_millis(1000),
        Some(Duration::from_millis(1000)),
    );
    assert_eq!(
        hold.on_event(Input::OptionUp { since_press: since }, ms(t, 4000)),
        HoldStep::Send
    );
}

#[test]
fn holding_option_after_two_taps_talks_rather_than_counting_three() {
    let t = ms(Instant::now(), 1000);
    let mut taps = Taps::default();
    let mut hold = Hold::default();
    for at in [0, 200] {
        taps.on_event(Input::OptionDown, ms(t, at));
        taps.on_event(UP, ms(t, at + 60));
        tap(&mut hold, ms(t, at));
    }
    taps.on_event(Input::OptionDown, ms(t, 400));
    let HoldStep::Wait(press) = hold.on_event(Input::OptionDown, ms(t, 400)) else {
        panic!("a press should wait for the timer");
    };
    assert_eq!(
        hold.on_timer(press, Duration::MAX, ms(t, 400) + HOLD),
        HoldStep::Start
    );
    assert_eq!(taps.on_event(UP, ms(t, 1500)), TapStep::Nothing);
    assert_eq!(hold.on_event(UP, ms(t, 1500)), HoldStep::Send);
}

#[test]
fn a_change_of_option_right_after_thingys_own_key_is_its_own() {
    posting_press();
    assert!(own_modifier());
}

#[test]
fn a_voice_note_waits_three_seconds_and_live_talk_a_quarter() {
    assert_eq!(hold_for(Act::RecordNote), NOTE_HOLD);
    assert_eq!(NOTE_HOLD, Duration::from_secs(3));
    assert_eq!(hold_for(Act::Live), HOLD);
    assert_eq!(hold_for(Act::Nothing), HOLD);
}
