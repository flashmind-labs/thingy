use super::*;

#[test]
fn video_keys_only_go_to_youtube_and_full_screen_to_any_video_site() {
    assert!(video_in("Lofi beats - YouTube", Some(Video::PlayPause)));
    assert!(!video_in("Stranger Things | Netflix", Some(Video::Seek(5))));
    assert!(video_in("Stranger Things | Netflix", None));
    assert!(!video_in("Inbox - Gmail", None));
    assert_eq!(video_key(Video::Seek(5)), "5");
    assert_eq!(video_key(Video::PlayPause), "k");
    assert_eq!(video_key(Video::Back), "j");
}
