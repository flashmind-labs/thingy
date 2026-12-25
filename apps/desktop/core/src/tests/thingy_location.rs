use super::*;

const HOME: Fix = Fix {
    latitude: 48.8584,
    longitude: 2.2945,
    accuracy: 10.0,
};

fn north_of_home(meters: f64) -> Fix {
    Fix {
        latitude: HOME.latitude + meters / 111_195.0,
        ..HOME
    }
}

#[test]
fn a_report_stands_for_a_minute() {
    let last = LastReport::default();
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    assert!(last.stale(at));

    last.note(HOME, at);
    assert!(!last.stale(at + Duration::from_secs(59)));
    assert!(last.stale(at + Duration::from_secs(60)));
    // The clock was set back: the report's age is unknown.
    assert!(last.stale(at - Duration::from_secs(1)));

    last.clear();
    assert!(last.stale(at));
}

#[test]
fn the_timer_reports_only_a_phone_that_moved() {
    let last = LastReport::default();
    assert!(last.worth_sending(HOME, LocateReason::Timer));

    last.note(HOME, SystemTime::now());
    assert!(!last.worth_sending(north_of_home(40.0), LocateReason::Timer));
    assert!(last.worth_sending(north_of_home(60.0), LocateReason::Timer));
    assert!(last.worth_sending(HOME, LocateReason::User));
}
