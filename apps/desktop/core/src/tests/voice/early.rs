use super::*;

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
