use super::*;

fn at(t: Instant, ms: u64) -> Instant {
    t + Duration::from_millis(ms)
}

#[test]
fn a_hold_talks_and_sends_on_release() {
    let t = Instant::now();
    let mut keys = Keys::default();
    assert_eq!(keys.press(t), Press::Talk);
    // A held key repeats.
    assert_eq!(keys.press(at(t, 300)), Press::Nothing);
    assert_eq!(keys.release(at(t, 1200)), Release::Send);
    assert_eq!(keys.release(at(t, 1300)), Release::Nothing);
}

#[test]
fn two_quick_taps_toggle_live_mode() {
    let t = Instant::now();
    let mut keys = Keys::default();
    assert_eq!(keys.press(t), Press::Talk);
    assert_eq!(keys.release(at(t, 120)), Release::Tap);
    assert_eq!(keys.press(at(t, 300)), Press::ToggleLive);
    // The second press's release does nothing.
    assert_eq!(keys.release(at(t, 400)), Release::Nothing);
    // The next press talks again.
    assert_eq!(keys.press(at(t, 600)), Press::Talk);
}

#[test]
fn a_slow_second_tap_talks() {
    let t = Instant::now();
    let mut keys = Keys::default();
    keys.press(t);
    assert_eq!(keys.release(at(t, 100)), Release::Tap);
    assert_eq!(
        keys.press(at(t, 100) + DOUBLE + Duration::from_millis(1)),
        Press::Talk
    );
}

#[test]
fn follow_ups_go_to_the_drive_chat_until_it_idles() {
    let t = Instant::now();
    assert!(matches!(DriveChat::at(None, t), DriveChat::New(_)));
    let chat = Uuid::new_v4();
    assert_eq!(
        DriveChat::at(Some((chat, t)), t + Duration::from_secs(9 * 60)),
        DriveChat::Same(chat)
    );
    let later = DriveChat::at(Some((chat, t)), t + IDLE);
    assert!(matches!(later, DriveChat::New(id) if id != chat));
}

#[test]
fn option_space_drives_when_control_space_switches_input_sources() {
    // One input source: nothing to switch, whatever the shortcut says.
    assert!(!control_space_switches(None, 1));
    // macOS's default: on, Control+Space.
    assert!(control_space_switches(None, 2));
    let off = SymbolicKey {
        enabled: Some(false),
        ..SymbolicKey::default()
    };
    assert!(!control_space_switches(Some(off), 2));
    let moved = SymbolicKey {
        enabled: Some(true),
        key_code: Some(49),
        modifiers: Some(1 << 19),
    };
    assert!(!control_space_switches(Some(moved), 3));
    assert_eq!(Hotkey::pick(true), Hotkey::OptionSpace);
    assert_eq!(Hotkey::pick(false).shortcut(), "Control+Space");
    assert_eq!(Hotkey::OptionSpace.to_string(), "Option+Space");
}

#[test]
fn a_whole_request_meant_for_thingy_starts_early() {
    let sure = UtteranceCheck {
        addressed: 0.9,
        complete: 0.8,
    };
    assert!(starts_early(&sure));
    let cut_off = UtteranceCheck {
        addressed: 0.95,
        complete: 0.4,
    };
    assert!(!starts_early(&cut_off));
    let not_for_us = UtteranceCheck {
        addressed: 0.3,
        complete: 0.9,
    };
    assert!(!starts_early(&not_for_us));
}

#[test]
fn letting_go_keeps_the_same_request_and_corrects_another() {
    assert_eq!(Finish::of("Open Safari", "open safari."), Finish::Same);
    assert_eq!(
        Finish::of("Open Safari", "Open Safari and go to the news"),
        Finish::Correction(
            "The user finished speaking; full request: Open Safari and go to the news".into()
        )
    );
}
