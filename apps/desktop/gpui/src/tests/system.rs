use super::{
    links::DeepLink,
    menu::{self, Command, Entry, Pick, RecentChat, TrayItem, TrayState},
    notify::{self, Reply},
    open::action_for,
};
use serde_json::json;
use thingy_desktop_core::{center::CenterTarget, state::LinkState};
use thingy_proto::{McpCallback, Notice, Session};

fn linked() -> TrayState {
    TrayState {
        link: LinkState::Linked,
        signed_out: false,
        recent: vec![RecentChat {
            id: "4b7e2f0a-1c3d-4e5f-8a9b-0c1d2e3f4a5b".into(),
            title: "Trip plans".into(),
        }],
    }
}

fn items(state: &TrayState) -> Vec<TrayItem> {
    state
        .entries()
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Item { item, .. } => Some(item),
            _ => None,
        })
        .collect()
}

#[test]
fn a_linked_menu_has_the_assistants_items_and_recent() {
    let state = linked();
    let items = items(&state);

    assert!(items.contains(&TrayItem::New));
    assert!(items.contains(&TrayItem::Memories));
    assert!(!items.contains(&TrayItem::Link));
    assert!(
        state
            .entries()
            .contains(&Entry::Recent(state.recent.clone()))
    );
}

#[test]
fn an_unlinked_menu_offers_signing_in_instead() {
    let state = TrayState {
        signed_out: true,
        ..TrayState::default()
    };
    let entries = state.entries();

    assert!(!items(&state).contains(&TrayItem::New));
    assert!(entries.iter().any(|entry| matches!(
        entry,
        Entry::Item {
            item: TrayItem::Link,
            title: "Sign in",
            ..
        }
    )));
    assert!(entries.iter().any(|entry| matches!(
        entry,
        Entry::Item {
            item: TrayItem::Status,
            title: "Signed out of the Thingy server",
            enabled: false,
            ..
        }
    )));
}

#[test]
fn menu_ids_read_back_as_picks() {
    assert_eq!(
        Pick::parse("report-problem"),
        Some(Pick::Item(TrayItem::ReportProblem))
    );
    assert_eq!(
        Pick::parse("open-center"),
        Some(Pick::Item(TrayItem::OpenCenter))
    );
    assert_eq!(Pick::parse("chat:abc"), Some(Pick::Chat("abc".into())));
    assert_eq!(Pick::parse("recent"), None);
    assert_eq!(
        Pick::parse(&menu::chat_id(&linked().recent[0])),
        Some(Pick::Chat("4b7e2f0a-1c3d-4e5f-8a9b-0c1d2e3f4a5b".into()))
    );
}

#[test]
fn items_open_their_view_only_when_linked() {
    let unlinked = TrayState::default();
    let pick = Pick::Item(TrayItem::Memories);

    assert_eq!(
        menu::command(&pick, &linked()),
        Command::Open(Some(CenterTarget::Memories))
    );
    assert_eq!(menu::command(&pick, &unlinked), Command::Open(None));
    assert_eq!(
        menu::command(&Pick::Item(TrayItem::Link), &unlinked),
        Command::Open(Some(CenterTarget::Settings))
    );
    assert_eq!(
        menu::command(&Pick::Item(TrayItem::ReportProblem), &unlinked),
        Command::Open(Some(CenterTarget::Report))
    );
    assert_eq!(
        menu::command(&Pick::Item(TrayItem::New), &linked()),
        Command::Open(Some(CenterTarget::Chat { session: None }))
    );
    assert_eq!(
        menu::command(&Pick::Item(TrayItem::Quit), &unlinked),
        Command::Quit
    );
    assert_eq!(
        menu::command(&Pick::Item(TrayItem::Hotkey), &unlinked),
        Command::Nothing
    );
}

#[test]
fn a_recent_chat_opens_that_chat() {
    let pick = Pick::Chat("4b7e2f0a-1c3d-4e5f-8a9b-0c1d2e3f4a5b".into());
    let Command::Open(Some(CenterTarget::Chat { session: Some(id) })) =
        menu::command(&pick, &linked())
    else {
        panic!("not a chat");
    };

    assert_eq!(id.to_string(), "4b7e2f0a-1c3d-4e5f-8a9b-0c1d2e3f4a5b");
}

#[test]
fn recent_is_the_newest_five_by_time() {
    let chats = (0..7)
        .map(|n| Session {
            id: format!("chat-{n}"),
            title: if n == 6 {
                String::new()
            } else {
                format!("Chat {n}")
            },
            pinned: n == 0,
            updated_at: n,
        })
        .collect();
    let recent = menu::recent(chats);

    assert_eq!(recent.len(), menu::RECENT);
    assert_eq!(recent[0].id, "chat-6");
    assert_eq!(recent[0].title, "New chat");
    assert_eq!(recent[4].id, "chat-2");
}

#[test]
fn targets_name_the_shells_actions() {
    assert_eq!(
        action_for(&CenterTarget::Memories),
        ("thingy::ShowMemories", None)
    );
    assert_eq!(
        action_for(&CenterTarget::Settings),
        ("thingy::OpenSettings", None)
    );
    assert_eq!(
        action_for(&CenterTarget::Report),
        ("thingy::ReportProblem", None)
    );
    assert_eq!(
        action_for(&CenterTarget::Group { id: "g1".into() }),
        ("thingy::OpenGroup", Some(json!({ "id": "g1" })))
    );
}

#[test]
fn links_read_the_same_under_either_scheme() {
    for scheme in ["thingy", "thingy-next"] {
        assert_eq!(
            DeepLink::parse(&format!("{scheme}://login?token=abc%20d")),
            Some(DeepLink::Login("abc d".into()))
        );
        assert_eq!(
            DeepLink::parse(&format!("{scheme}://oauth?code=c1&state=s1")),
            Some(DeepLink::McpFinished(McpCallback {
                code: "c1".into(),
                state: "s1".into(),
                issuer: None,
            }))
        );
        assert_eq!(
            DeepLink::parse(&format!("{scheme}://oauth?error=access_denied")),
            Some(DeepLink::McpCancelled)
        );
        assert_eq!(
            DeepLink::parse(&format!("{scheme}://assistant/abc")),
            Some(DeepLink::Assistant("thingy://assistant/abc".into()))
        );
    }

    assert_eq!(DeepLink::parse("thingy://login"), None);
    assert_eq!(DeepLink::parse("thingy-nextish://login?token=a"), None);
    assert_eq!(DeepLink::parse("https://example.com"), None);
}

#[test]
fn notification_buttons_answer_and_the_body_opens() {
    assert_eq!(notify::reply(None), Reply::Open);
    assert_eq!(notify::reply(Some("allow")), Reply::Answer(true));
    assert_eq!(notify::reply(Some("deny")), Reply::Answer(false));
    assert_eq!(notify::reply(Some("other")), Reply::Nothing);
}

#[test]
fn a_notice_that_asks_nothing_has_no_buttons() {
    let notice = Notice {
        title: "Done".into(),
        body: "The summary is ready".into(),
        session_id: "s1".into(),
        app: None,
        approval: None,
        changed: false,
        group: false,
    };
    let notification = notify::notification("thingy-1".into(), &notice);

    assert_eq!(notification.title.as_ref(), "Done");
    assert!(notification.actions.is_empty());
}
