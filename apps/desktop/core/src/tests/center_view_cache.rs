use super::*;
use tempfile::TempDir;

/// Waiting views are written at once on quitting, and starting over leaves no file.
#[test]
fn views_survive_a_quit_and_go_when_cleared() {
    let dir = TempDir::new().expect("a temp dir");
    let path = dir.path().join("views.json");
    let cache = ViewCache::load(path.clone(), "0.1.0");

    for n in 0..20 {
        cache_view(&cache, View::Palette, &n);
    }

    cache.flush();
    let reopened = ViewCache::load(path.clone(), "0.1.0");
    assert_eq!(reopened.get(View::Palette), Some(19.into()));

    cache_view(&cache, View::Palette, &"late");
    cache.clear();
    assert!(!path.exists());
    assert_eq!(cache.get(View::Palette), None);
}
