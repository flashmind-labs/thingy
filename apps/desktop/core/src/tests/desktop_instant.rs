use super::*;

const SCREEN: Rect = Rect {
    x: 0.0,
    y: 25.0,
    width: 1441.0,
    height: 875.0,
};

#[test]
fn halves_split_the_free_area_with_nothing_left_over() {
    let left = tiled(SCREEN, Tile::LeftHalf);
    let right = tiled(SCREEN, Tile::RightHalf);
    assert_eq!(left.width, 720.0);
    assert_eq!(right.x, 720.0);
    assert_eq!(left.width + right.width, SCREEN.width);
    assert_eq!((left.y, left.height), (SCREEN.y, SCREEN.height));
    assert_eq!(tiled(SCREEN, Tile::Fill), SCREEN);
}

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

#[test]
fn knows_browsers_by_their_app_names() {
    assert!(is_browser("Google Chrome"));
    assert!(is_browser("safari"));
    assert!(!is_browser("Notes"));
}
