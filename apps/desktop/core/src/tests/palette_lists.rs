use super::*;
use thingy_proto::MemorySource;

fn memory(content: &str) -> Memory {
    Memory {
        id: "m".to_owned(),
        content: content.to_owned(),
        category: "facts".to_owned(),
        source: MemorySource::User {},
        updated: "2026-01-01".to_owned(),
        valid_from: None,
        valid_until: None,
        quote: None,
        at: None,
        kind: None,
        chat: None,
        chat_deleted: false,
    }
}

#[test]
fn cached_lists_are_searchable_before_the_server_answers() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("views.json");
    let views = ViewCache::load(path.clone(), "0.2.0");
    let lists = PaletteLists {
        memories: Some(vec![memory("likes tea")]),
        ..PaletteLists::default()
    };
    views.put(View::Palette, serde_json::to_value(lists)?);
    views.write_unsaved();
    let upgraded = ViewCache::load(path, "0.2.1");
    let cache = PaletteCache::load(Arc::new(upgraded), Events::new(), true)?;
    let index: serde_json::Value = serde_json::from_str(&cache.held().index)?;
    assert_eq!(index["memories"][0]["title"], "likes tea");
    assert_eq!(index["memories"][0]["keys"][0], "likes tea");
    Ok(())
}

/// A list that does not survive the file would leave the next launch
/// empty, and only log it.
#[test]
fn lists_come_back_from_the_views_file() {
    let lists = PaletteLists {
        memories: Some(vec![memory("likes tea")]),
        chats: Some(Vec::new()),
        ..PaletteLists::default()
    };
    let saved = serde_json::to_value(&lists).expect("the lists are plain data");
    let back: PaletteLists = serde_json::from_value(saved).expect("they read back");
    assert_eq!(back.memories.expect("kept")[0].content, "likes tea");
    assert!(back.chats.is_none(), "chats have their own file");
}

/// The file an app with projects and machines wrote still gives its memories.
#[test]
fn lists_an_older_app_saved_still_read() {
    let saved = serde_json::json!({
        "memories": [memory("likes tea")],
        "routines": null,
        "machines": [],
        "projects": [],
        "retired_places": [],
    });
    let back: PaletteLists = serde_json::from_value(saved).expect("they read back");
    assert_eq!(back.memories.expect("kept")[0].content, "likes tea");
}
