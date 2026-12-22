use super::*;

#[test]
fn an_unfinished_read_waits_a_day_after_it_started() {
    let now = Utc::now();
    let read = |attempted: Option<TimeDelta>, finished| ProfileRead {
        read_before: None,
        finished,
        attempted_at: attempted.map(|ago| now - ago),
    };
    assert!(due(&read(None, false), now));
    assert!(!due(&read(Some(TimeDelta::minutes(5)), false), now));
    assert!(!due(&read(Some(TimeDelta::hours(23)), false), now));
    assert!(due(&read(Some(TimeDelta::hours(25)), false), now));
    assert!(!due(&read(None, true), now));
    assert!(!due(&read(Some(TimeDelta::days(3)), true), now));
}
