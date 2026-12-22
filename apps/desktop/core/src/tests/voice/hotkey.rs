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
fn a_key_before_the_first_tap_does_not_stop_the_run() {
    let t = ms(Instant::now(), 1000);
    let mut tap = Taps::default();
    tap.on_event(Input::OptionDown, t);
    tap.on_event(up_after_press(100), ms(t, 50));
    tap.on_event(Input::OptionDown, ms(t, 150));
    assert_eq!(tap.on_event(up_after_press(300), ms(t, 200)), TapStep::Two);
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
fn a_press_thingy_posted_is_not_the_users() {
    let ms = Duration::from_millis;
    // Thingy clicked 10 ms ago, and that is the last press: not the user's.
    assert_eq!(user_since_press(ms(12), Some(ms(10))), Duration::MAX);
    // The user pressed after Thingy did.
    assert_eq!(user_since_press(ms(5), Some(ms(400))), ms(5));
    // Thingy never posted anything.
    assert_eq!(user_since_press(ms(5), None), ms(5));
}
