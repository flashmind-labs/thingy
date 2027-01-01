use super::*;
use crate::{identity::load_or_create, link::LOCAL_SERVER};
use tempfile::TempDir;
use thingy_proto::{ChatInfo, ChatKind, ChatMessage, MessageBody, Update, UpdatePage};
use uuid::Uuid;

async fn app(dir: &TempDir, server: bool) -> Arc<Thingy> {
    let identity = load_or_create(&dir.path().join("identity.key")).expect("a key is made");
    let file = StateFile::new(dir.path().join("state.json"));
    let (thingy, _notices) = Thingy::start(Setup {
        identity,
        server,
        file,
        chats: Chats::load(dir.path().join("sync")),
        events: Events::new(),
        local: Some(LOCAL_SERVER),
        version: "0.1.0",
    });
    thingy
}

// The clock is paused, so tokio moves it straight to the next timer
// instead of the test sleeping.

/// Puts one chat in the app's copy, and returns its id.
fn keep_a_chat(chats: &Chats) -> Uuid {
    let id = Uuid::new_v4();
    let message = |message_id, body| Update::Message {
        update_id: message_id,
        chat_id: id,
        message: ChatMessage {
            id: message_id,
            turn_id: None,
            timestamp: message_id,
            body,
            copied: false,
            posted: false,
            mentions: Vec::new(),
        },
    };
    chats.apply(UpdatePage {
        updates: vec![
            Update::Chat {
                update_id: 1,
                chat: ChatInfo {
                    id,
                    kind: ChatKind::Session {},
                    title: "Lunch".into(),
                    pinned: false,
                    members: Vec::new(),
                    apps_shared: true,
                    bot_id: None,
                    archived: false,
                    unread: false,
                    shared_from: None,
                    newest_only: false,
                    pin_order: None,
                },
            },
            message(
                2,
                MessageBody::Tool {
                    call_id: "c2".into(),
                    name: "search_mail".into(),
                    output: "{}".into(),
                    success: true,
                },
            ),
        ],
        last: 2,
        more: false,
        reset: false,
    });
    id
}

#[tokio::test]
async fn signing_out_keeps_the_chats_and_a_removed_key_drops_them() {
    let dir = TempDir::new().expect("a temp dir");
    let thingy = app(&dir, true).await;
    thingy.set_link_state(LinkState::Linked);
    keep_a_chat(thingy.chats());

    thingy.sign_out().await;
    let on_disk = || StateFile::new(dir.path().join("state.json")).load();
    assert!(on_disk().signed_out, "a sign-out is on disk at once");
    thingy.flush();
    assert!(dir.path().join("sync/index.json").exists());

    // Many changes in a row end with the last one on disk.
    for n in 0..50 {
        thingy.set_session(Some(n.to_string()));
    }
    thingy.flush();
    assert_eq!(on_disk().session.as_deref(), Some("49"));

    // Another server's refusal is no removal.
    thingy.failed(Refusal::NotInvited.into());
    assert!(dir.path().join("sync/index.json").exists());

    let error = thingy.failed(Refusal::Revoked.into());
    assert!(matches!(error, DesktopError::Revoked), "{error:?}");
    assert!(!dir.path().join("sync").exists());
    assert!(thingy.chats().sessions().is_none());
}
