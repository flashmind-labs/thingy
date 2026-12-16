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
fn a_missing_file_starts_empty() {
    let cache = ViewCache::load(path(), "1.0.0");
    assert_eq!(cache.get(View::Palette), None);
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
fn an_unchanged_view_is_not_written_again() {
    let cache = ViewCache::load(path(), "1.0.0");
    assert!(cache.put(View::Palette, json!([])));
    // A writer is due and has not run: it will write this one too.
    assert!(!cache.put(View::Palette, json!([0])));
    cache.write_unsaved();
    assert!(!cache.put(View::Palette, json!([0])));
    assert!(cache.put(View::Palette, json!([1])));
    cache.write_unsaved();
    cache.clear();
}

#[test]
fn another_version_keeps_the_views_it_knows() {
    let path = path();
    let older = json!({
        "format": FORMAT,
        "app": "1.0.0",
        "views": {"home": {}, "palette": {"memories": []}},
    });
    fs::create_dir_all(path.parent().expect("a folder")).expect("the folder is made");
    fs::write(&path, older.to_string()).expect("the file is written");
    let upgraded = ViewCache::load(path.clone(), "1.0.1");
    assert_eq!(upgraded.get(View::Palette), Some(json!({"memories": []})));

    let old = json!({"format": FORMAT + 1, "app": "1.0.0", "views": {"palette": {}}});
    fs::write(&path, old.to_string()).expect("the file is written");
    assert_eq!(
        ViewCache::load(path.clone(), "1.0.0").get(View::Palette),
        None
    );
    upgraded.clear();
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

#[tokio::test(start_paused = true)]
async fn a_burst_of_changes_is_written_once_after_the_wait() {
    let path = path();
    let cache = Arc::new(ViewCache::load(path.clone(), "1.0.0"));
    assert!(cache.put(View::Palette, json!({"memories": [1]})));
    let writer = tokio::spawn(write_later(cache.clone()));
    tokio::task::yield_now().await;
    tokio::time::advance(WRITE_AFTER / 2).await;

    assert!(!cache.put(View::Palette, json!({"memories": [2]})));
    assert!(!path.exists());

    writer.await.unwrap();
    let saved = ViewCache::load(path.clone(), "1.0.0");
    assert_eq!(saved.get(View::Palette), Some(json!({"memories": [2]})));
    assert!(cache.put(View::Palette, json!({"memories": [3]})));
    cache.clear();
}

#[test]
fn quitting_writes_what_waits_and_nothing_when_all_is_written() {
    let path = path();
    let cache = ViewCache::load(path.clone(), "1.0.0");
    cache.flush();
    assert!(!path.exists());

    assert!(cache.put(View::Palette, json!([1])));
    cache.flush();
    let saved = ViewCache::load(path.clone(), "1.0.0");
    assert_eq!(saved.get(View::Palette), Some(json!([1])));
    cache.clear();
}
