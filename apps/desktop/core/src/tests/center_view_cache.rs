use super::*;
use serde_json::json;
use uuid::Uuid;

/// A path in a fresh directory of its own.
fn path() -> PathBuf {
    std::env::temp_dir()
        .join(format!("thingy-views-{}", Uuid::new_v4()))
        .join("views.json")
}

#[test]
fn saved_views_come_back() {
    let path = path();
    let cache = ViewCache::load(path.clone(), "1.0.0");
    assert!(cache.put(View::Palette, json!({"memories": []})));
    cache.write_unsaved();

    let again = ViewCache::load(path.clone(), "1.0.0");
    assert_eq!(again.get(View::Palette), Some(json!({"memories": []})));
    again.clear();
    assert!(!path.exists());
    assert_eq!(again.get(View::Palette), None);
}

#[test]
fn a_broken_file_is_dropped() {
    let path = path();
    let cache = ViewCache::load(path.clone(), "1.0.0");
    cache.put(View::Palette, json!({}));
    cache.write_unsaved();

    for broken in [&b"{\"format\":1,"[..], b"", b"\x00\xff", b"{\"views\":{}}"] {
        fs::write(&path, broken).expect("the file is written");
        assert_eq!(
            ViewCache::load(path.clone(), "1.0.0").get(View::Palette),
            None
        );
    }
    // Writing again replaces it.
    let fresh = ViewCache::load(path.clone(), "1.0.0");
    fresh.put(View::Palette, json!({"a": 1}));
    fresh.write_unsaved();
    assert_eq!(
        ViewCache::load(path.clone(), "1.0.0").get(View::Palette),
        Some(json!({"a": 1}))
    );
    fresh.clear();
}
