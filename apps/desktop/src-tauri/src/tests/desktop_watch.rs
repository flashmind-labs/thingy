use super::*;
use thingy_proto::desktop::{TableId, Tree};

#[test]
fn what_is_noticed_close_together_goes_out_in_one_look() {
    let start = Instant::now();
    let mut throttle = Throttle::new(PUSH_GAP);
    assert_eq!(throttle.due(start), None);

    throttle.note(Noticed::Start);
    assert_eq!(throttle.due(start), Some(vec![Noticed::Start]));

    // Three notifications within the gap wait for it, then go as one.
    throttle.note(Noticed::Value);
    throttle.note(Noticed::Title);
    throttle.note(Noticed::Value);
    let soon = start + Duration::from_millis(100);
    assert_eq!(throttle.due(soon), None);
    assert_eq!(throttle.until(soon), Duration::from_millis(150));
    assert!(throttle.waiting());

    let later = start + PUSH_GAP;
    assert_eq!(
        throttle.due(later),
        Some(vec![Noticed::Title, Noticed::Value])
    );
    assert!(!throttle.waiting());
    assert_eq!(throttle.due(later + PUSH_GAP), None);
}

#[test]
fn at_most_four_looks_a_second_however_much_is_noticed() {
    let start = Instant::now();
    let mut throttle = Throttle::new(PUSH_GAP);
    let mut looks = 0;

    for ms in (0..1000).step_by(10) {
        throttle.note(Noticed::Pixels);

        if throttle.due(start + Duration::from_millis(ms)).is_some() {
            looks += 1;
        }
    }

    assert_eq!(looks, 4);
}

#[test]
fn a_frame_counts_as_changed_when_a_sample_moves_past_the_step() {
    let mut gate = FrameGate::default();
    assert!(!gate.changed(vec![100; 8]));
    assert!(!gate.changed(vec![104; 8]));

    // Small moves add up against the baseline, which only moves on a change.
    let mut drifted = vec![100; 8];
    drifted[3] = 107;
    assert!(gate.changed(drifted.clone()));
    assert!(!gate.changed(drifted));
    assert!(gate.changed(vec![100; 9]));
}

#[test]
fn luma_reads_bgra_rows_with_padding() {
    // Two pixels a row, three bytes of padding: white, black; blue, red.
    let bgra = [
        255, 255, 255, 255, 0, 0, 0, 255, 9, 9, 9, //
        255, 0, 0, 255, 0, 0, 255, 255, 9, 9, 9,
    ];
    assert_eq!(luma(&bgra, 2, 2, 11), vec![255, 0, 28, 76]);
    // A short buffer reads as black rather than failing.
    assert_eq!(luma(&bgra[..4], 2, 1, 8), vec![255, 0]);
}

#[test]
fn notifications_map_to_what_they_say_changed() {
    for name in NOTIFICATIONS {
        assert!(noticed(name).is_some(), "{name}");
    }

    assert_eq!(noticed("AXLoadComplete"), Some(Noticed::Loaded));
    assert_eq!(noticed("AXSelectedTextChanged"), None);
}

#[test]
fn only_a_screen_that_shows_something_else_goes_out() {
    let update = |table: u64, focused: Option<&str>| ScreenUpdate {
        seq: table,
        tree: Tree {
            app: "Notes".into(),
            window: Some("Notes".into()),
            text: "[1] button \"New Note\" @40,12".into(),
            elements: 1,
            truncated: false,
            table: Some(TableId(table)),
        },
        focused: focused.map(Into::into),
        url: None,
        loading: false,
        noticed: vec![Noticed::Pixels],
    };

    assert!(differs(None, &update(1, None)));
    assert!(!differs(Some(&update(1, None)), &update(2, None)));
    assert!(differs(
        Some(&update(1, None)),
        &update(1, Some("text field \"Search\""))
    ));
}
