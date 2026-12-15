use super::*;
use std::time::Duration;

fn fix(place: Option<&str>, updated_at: DateTime<Utc>) -> Location {
    Location {
        latitude: 35.69384,
        longitude: 139.70341,
        accuracy: 12.0,
        timezone: "Asia/Tokyo".into(),
        place: place.map(Into::into),
        updated_at,
    }
}

#[test]
fn location_line_gives_only_coordinates_and_age() {
    let now = Utc::now();
    let loc = fix(
        Some("Shinjuku, Tokyo, Japan"),
        now - Duration::from_secs(180),
    );
    assert_eq!(
        location_line(&loc, now),
        "Location: 35.6938 N, 139.7034 E (3 min ago)"
    );
}

#[test]
fn spoken_messages_get_voice_lines_and_drive_with_a_mac() {
    assert!(voice_lines(false, false, true).is_empty());
    assert_eq!(voice_lines(true, false, true), vec![SPOKEN]);
    assert_eq!(voice_lines(false, true, false), vec![SPOKEN, LIVE]);
    assert_eq!(voice_lines(false, true, true), vec![SPOKEN, LIVE, DRIVE]);
    assert!(DRIVE.contains("ask them first"));
}
