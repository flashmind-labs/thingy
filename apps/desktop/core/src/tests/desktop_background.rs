use super::*;
use crate::desktop::hands::{Rect, Way};

const OFF: Setting = Setting {
    on: false,
    bring_forward: false,
};
const ON: Setting = Setting {
    on: true,
    bring_forward: false,
};
const ON_FORWARD: Setting = Setting {
    on: true,
    bring_forward: true,
};

fn background(bring_forward: bool) -> Mode {
    Mode {
        work: Work::Background,
        bring_forward,
    }
}

fn foreground() -> Mode {
    Mode::default()
}

#[test]
fn the_setting_decides_unless_the_planner_asks() {
    assert_eq!(Mode::of(OFF, None).work, Work::Foreground);
    assert_eq!(Mode::of(ON, None).work, Work::Background);
    // The planner may always ask for the background.
    assert_eq!(Mode::of(OFF, Some(Work::Background)).work, Work::Background);
    // It gets the front only when the setting allows that.
    assert_eq!(Mode::of(OFF, Some(Work::Foreground)).work, Work::Foreground);
    assert_eq!(Mode::of(ON, Some(Work::Foreground)).work, Work::Background);
    assert_eq!(
        Mode::of(ON_FORWARD, Some(Work::Foreground)).work,
        Work::Foreground
    );
    assert!(Mode::of(ON_FORWARD, None).bring_forward);
}

#[test]
fn the_foreground_keeps_its_ways_and_ends_with_real_input() {
    let plain = Place::default();
    let text = Place {
        chrome_page: true,
        page_text: true,
    };

    assert_eq!(
        routes(foreground(), Action::Press, plain),
        [Route::Accessibility, Route::Posted, Route::Real]
    );
    assert_eq!(
        routes(foreground(), Action::Press, text),
        [Route::Accessibility, Route::Real]
    );
    assert_eq!(
        routes(foreground(), Action::Click, plain),
        [Route::Posted, Route::Real]
    );
    assert_eq!(
        routes(foreground(), Action::Key, plain),
        [Route::Accessibility, Route::Real]
    );
    assert_eq!(
        routes(foreground(), Action::Scroll, plain),
        [Route::Posted, Route::Real]
    );
    assert_eq!(routes(foreground(), Action::Drag, plain), [Route::Real]);
}

#[test]
fn the_background_never_uses_real_input() {
    let places = [
        Place::default(),
        Place {
            chrome_page: true,
            page_text: false,
        },
        Place {
            chrome_page: true,
            page_text: true,
        },
    ];
    let actions = [
        Action::Press,
        Action::Click,
        Action::Key,
        Action::Scroll,
        Action::Drag,
    ];

    for mode in [background(false), background(true)] {
        for action in actions {
            for place in places {
                let ways = routes(mode, action, place);
                assert!(
                    !ways.contains(&Route::Real),
                    "{action:?} {place:?}: {ways:?}"
                );
            }
        }
    }
}

#[test]
fn the_background_presses_through_accessibility_then_the_app_or_the_page() {
    let mode = background(false);
    let page = Place {
        chrome_page: true,
        page_text: true,
    };

    assert_eq!(
        routes(mode, Action::Press, Place::default()),
        [Route::Accessibility, Route::Posted]
    );
    assert_eq!(
        routes(mode, Action::Press, page),
        [Route::Accessibility, Route::Chrome, Route::Posted]
    );
    assert_eq!(
        routes(mode, Action::Key, Place::default()),
        [Route::Accessibility, Route::Posted]
    );
    assert_eq!(
        routes(mode, Action::Scroll, Place::default()),
        [Route::Posted]
    );
    // A drag has no way without the real pointer.
    assert!(routes(mode, Action::Drag, Place::default()).is_empty());
}

#[test]
fn past_its_ways_the_background_refuses_or_comes_forward_as_set() {
    assert_eq!(fallback(foreground(), Some("Slack")), Fallback::Nothing);
    assert_eq!(
        fallback(background(true), Some("Slack")),
        Fallback::BringForward
    );
    assert_eq!(fallback(background(true), None), Fallback::BringForward);
    assert_eq!(
        fallback(background(false), Some("Slack")),
        Fallback::Refuse(Refusal::Covered { by: "Slack".into() })
    );
    assert_eq!(
        fallback(background(false), None),
        Fallback::Refuse(Refusal::NeedsFront)
    );
}

#[test]
fn a_refusal_names_the_window_that_covers_the_spot() {
    let covered = Refusal::Covered { by: "Slack".into() };
    let reason = covered.reason("click Save", "Notes");
    assert!(reason.contains("Slack"), "{reason}");
    assert!(reason.contains("Notes"), "{reason}");
    assert!(
        Refusal::NeedsFront
            .reason("drag", "Notes")
            .contains("in front")
    );
}

fn shown(pid: i32, app: &str, x: f64, y: f64, width: f64, height: f64) -> Shown {
    Shown {
        pid,
        app: app.into(),
        frame: Rect {
            x,
            y,
            width,
            height,
        },
    }
}

#[test]
fn the_users_window_in_front_of_the_target_covers_it() {
    const OWN: i32 = 1;
    const NOTES: i32 = 20;
    let windows = [
        shown(OWN, "Thingy", 0.0, 0.0, 2000.0, 2000.0),
        shown(30, "Slack", 0.0, 0.0, 400.0, 400.0),
        shown(NOTES, "Notes", 200.0, 200.0, 600.0, 600.0),
    ];

    // Under Slack's window: covered, Thingy's own window aside.
    assert_eq!(
        covered_by(&windows, NOTES, OWN, 300.0, 300.0),
        Some("Slack".into())
    );
    // Where Notes shows itself: free.
    assert_eq!(covered_by(&windows, NOTES, OWN, 600.0, 600.0), None);
    // Outside Notes' window nothing of it is covered.
    assert_eq!(covered_by(&windows, NOTES, OWN, 100.0, 100.0), None);
}

#[test]
fn typing_in_the_background_leaves_out_real_keys() {
    let ways = vec![Way::RealKeys, Way::PostedKeys, Way::Accessibility];

    assert_eq!(typing_ways(foreground(), ways.clone()), ways);
    assert_eq!(
        typing_ways(background(true), ways),
        [Way::PostedKeys, Way::Accessibility]
    );
}

#[test]
fn a_task_keeps_its_target_when_the_planner_changes_its_mind() {
    let board = Board::new();
    board.set(OFF);
    assert!(board.begin(Some(Work::Background)).background());
    assert!(board.target(42, Some("Notes".into())));
    assert!(!board.target(42, None));
    assert_eq!(board.working().and_then(|w| w.app), Some("Notes".into()));

    assert!(!board.begin(Some(Work::Foreground)).background());
    assert_eq!(board.working().and_then(|w| w.target), Some(42));

    board.end();
    assert_eq!(board.working(), None);
    assert!(!board.target(7, None));
}
