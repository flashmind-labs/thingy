use super::*;

#[test]
fn local_times_read_in_the_users_zone() {
    let tokyo: Tz = "Asia/Tokyo".parse().expect("a known zone");
    assert_eq!(
        utc("2026-10-12T19:00:00", Some(tokyo)).unwrap(),
        "2026-10-12T10:00:00Z"
    );
    assert_eq!(
        utc("2026-10-12T19:00:00+09:00", None).unwrap(),
        "2026-10-12T10:00:00Z"
    );
    assert!(utc("tomorrow", None).is_err());
}
