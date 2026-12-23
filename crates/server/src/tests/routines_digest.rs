use super::*;

#[test]
fn lookback_clamps_last_run_within_window() {
    let now = Utc::now();
    assert_eq!(lookback_since(now, None), now - WINDOW);

    let recent = now - Days::hours(3);
    assert_eq!(lookback_since(now, Some(recent)), recent);

    let stale = now - Days::days(3);
    assert_eq!(lookback_since(now, Some(stale)), now - WINDOW);

    let future = now + Days::minutes(5);
    assert_eq!(lookback_since(now, Some(future)), now);
}

#[test]
fn a_digest_with_no_mail_has_nothing_to_tell() {
    let mut report = Report {
        checked: vec![Mailbox::Gmail],
        ..Report::default()
    };
    assert!(report.is_empty());

    report.failed.push(Mailbox::Fastmail);
    assert!(!report.is_empty(), "an unread mailbox is told");
}
