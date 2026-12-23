use super::*;

fn titles(entries: &[Entry]) -> Vec<&str> {
    entries.iter().map(|e| e.title.as_str()).collect()
}

#[test]
fn with_no_subscription_the_assistants_pages_are_not_found() {
    let lists = PaletteLists {
        without_subscription: true,
        ..PaletteLists::default()
    };
    let index = build_index(&lists);
    assert_eq!(titles(&index.actions), ["Settings"]);
    assert_eq!(
        titles(&index.settings),
        ["Launch at login", "Voice notes", "When I stop talking"]
    );
    // With one, all of them are there.
    let all = build_index(&PaletteLists::default());
    assert!(titles(&all.actions).contains(&"Memories"));
    assert!(titles(&all.settings).contains(&"Account"));
}

#[test]
fn chats_list_newest_first() {
    let session = |id: &str, updated_at| Session {
        id: id.to_owned(),
        title: id.to_owned(),
        pinned: id == "old",
        updated_at,
        bot_id: None,
        archived: false,
        unread: false,
    };
    let lists = PaletteLists {
        chats: Some(vec![session("old", 1), session("new", 5)]),
        ..PaletteLists::default()
    };
    let index = build_index(&lists);
    assert_eq!(titles(&index.chats), ["new", "old"]);
    // Each carries when it was last active; nothing else does.
    let times: Vec<_> = index.chats.iter().map(|e| e.updated_at).collect();
    assert_eq!(times, [Some(5), Some(1)]);
    assert!(index.settings.iter().all(|e| e.updated_at.is_none()));
}
