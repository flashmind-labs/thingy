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
