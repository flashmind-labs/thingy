use super::*;
use crate::thingy::ToolDetails;
use crate::{identity::load_or_create, link::LOCAL_SERVER};
use std::{collections::HashMap, future::pending, time::Duration};
use tempfile::TempDir;
use thingy_proto::{ChatInfo, ChatKind, ChatMessage, MessageBody, Update, UpdatePage};
use tokio::time::Instant;
use uuid::Uuid;

/// The app with no server, so nothing reaches a network.
async fn without_server(dir: &TempDir) -> Arc<Thingy> {
    app(dir, false).await
}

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

#[tokio::test]
async fn a_signed_out_mac_connects_to_nothing_and_signs_back_in_with_its_key() {
    let dir = TempDir::new().expect("a temp dir");
    // A file as an earlier run left it: linked, then signed out.
    fs::write(
        dir.path().join("state.json"),
        r#"{"link":"linked","signed_out":true}"#,
    )
    .expect("the state is written");
    let thingy = app(&dir, true).await;
    assert!(thingy.signed_out());
    assert_eq!(thingy.link_state(), LinkState::Unlinked);
    assert!(!thingy.linked());
    assert!(!thingy.has_server());
    let error = thingy.call(ListSessions {}).await.expect_err("signed out");
    assert!(matches!(error, DesktopError::Unlinked), "{error:?}");
    assert!(!thingy.following(), "no events stream was opened");
    // Signing in again is the one change: the same link, the same key.
    thingy.set_signed_out(false);
    assert!(!thingy.signed_out());
    assert!(thingy.linked());
    assert!(thingy.has_server());
    // The link set while signed out ends the sign-out.
    thingy.sign_out().await;
    assert!(thingy.signed_out());
    thingy.set_link_state(LinkState::Linked);
    assert!(!thingy.signed_out());
}

#[tokio::test]
async fn a_linked_saved_state_with_no_server_is_unlinked_and_calls_nothing() {
    let dir = TempDir::new().expect("a temp dir");
    let server = SecretKey::generate().public();
    // What a Mac linked to a server saved, started with the server switched off.
    fs::write(
        dir.path().join("state.json"),
        format!(r#"{{"link":"linked","server":"{server}"}}"#),
    )
    .expect("the state is written");
    let thingy = app(&dir, false).await;
    assert_eq!(thingy.link_state(), LinkState::Unlinked);
    assert!(!thingy.linked());
    assert!(!thingy.has_server());
    let error = thingy.call(ListSessions {}).await.expect_err("no server");
    assert!(matches!(error, DesktopError::NoServer), "{error:?}");
    assert!(!thingy.following(), "no events stream was opened");
    // The saved link is kept for the day the switch is on.
    let saved = fs::read_to_string(dir.path().join("state.json")).expect("state is kept");
    assert!(saved.contains("linked"));
}

#[tokio::test]
async fn a_server_is_a_link_only_once_the_app_is_linked() {
    let dir = TempDir::new().expect("a temp dir");
    let none = without_server(&dir).await;
    none.set_link_state(LinkState::Linked);
    assert!(!none.linked(), "a link with no server is no link");
    let dir = TempDir::new().expect("a temp dir");
    let thingy = app(&dir, true).await;
    assert!(!thingy.linked(), "a server alone is no link");
    thingy.set_link_state(LinkState::Linked);
    assert!(thingy.linked());
    thingy.set_link_state(LinkState::Revoked);
    assert!(!thingy.linked());
}

// The clock is paused, so tokio moves it straight to the next timer
// instead of the test sleeping.
#[tokio::test(start_paused = true)]
async fn a_connect_that_never_answers_gives_up_in_time() {
    let started = Instant::now();
    let connect = pending::<anyhow::Result<()>>();
    let error = connect_in_time(connect, CONNECT_TIMEOUT)
        .await
        .expect_err("a server that never answers is an error");
    assert_eq!(started.elapsed(), CONNECT_TIMEOUT);
    assert_eq!(error.to_string(), "the server did not answer in 15 seconds");
}

#[tokio::test]
async fn a_connected_assistant_is_used_at_once_and_saved_for_the_next_launch() {
    let dir = TempDir::new().expect("a temp dir");
    let thingy = without_server(&dir).await;
    assert_eq!(thingy.address(), None);
    let address = format!("iroh:{}", SecretKey::generate().public())
        .parse::<AssistantAddress>()
        .expect("an address");
    // The client dials on its first call, and none is made here.
    let client =
        Arc::new(client_at(&address.to_string(), &thingy.identity, "0.1.0").expect("a client"));

    assert!(!thingy.use_assistant(client.clone(), address.clone()));
    let choice = thingy.address().expect("it has a server now");
    assert_eq!(choice.address, address.to_string());
    assert_eq!(choice.source, AddressSource::Saved);
    assert!(thingy.linked(), "the assistant's owner is signed in");
    assert!(thingy.has_server());
    // The same address again is no move; another one is.
    assert!(!thingy.use_assistant(client, address.clone()));
    let other = format!("iroh:{}", SecretKey::generate().public())
        .parse::<AssistantAddress>()
        .expect("an address");
    let client =
        Arc::new(client_at(&other.to_string(), &thingy.identity, "0.1.0").expect("a client"));
    assert!(thingy.use_assistant(client, other.clone()));

    let saved = StateFile::new(dir.path().join("state.json")).load();
    assert_eq!(saved.assistant, Some(other));
    assert_eq!(saved.link, LinkState::Linked);
}

#[tokio::test]
async fn a_saved_address_that_no_longer_reads_keeps_the_rest_of_the_state() {
    let dir = TempDir::new().expect("a temp dir");
    fs::write(
        dir.path().join("state.json"),
        r#"{"link":"linked","assistant":"iroh:nonsense"}"#,
    )
    .expect("the state is written");
    let saved = StateFile::new(dir.path().join("state.json")).load();
    assert_eq!(saved.assistant, None);
    assert_eq!(saved.link, LinkState::Linked);
}

#[test]
fn a_server_that_did_not_answer_says_so_in_plain_words() {
    let unreachable = answers_this_key::<()>(Ok(Err(anyhow::anyhow!("no route"))));
    assert_eq!(
        unreachable.expect_err("it failed").to_string(),
        "Could not reach your assistant. Check the address, or try again in a minute."
    );
    let refused = answers_this_key::<()>(Ok(Err(ApiError::Unauthorized {}.into())));
    assert_eq!(
        refused.expect_err("it refused").to_string(),
        "That assistant belongs to another app. Create yours with the button above."
    );
    assert!(answers_this_key(Ok(Ok(()))).is_ok());
}

#[tokio::test]
async fn an_old_state_file_with_server_mode_still_loads_its_saved_assistant() {
    let dir = TempDir::new().expect("a temp dir");
    let started = std::env::var(SERVER_VARIABLE)
        .ok()
        .filter(|a| !a.trim().is_empty());

    if started.is_some() {
        return;
    }

    let saved = SecretKey::generate().public();
    fs::write(
        dir.path().join("state.json"),
        format!(r#"{{"link":"linked","server_mode":"this-mac","assistant":"iroh:{saved}"}}"#),
    )
    .expect("the state is written");
    let thingy = app(&dir, true).await;
    let choice = thingy.address().expect("the saved address");
    assert_eq!(choice.source, AddressSource::Saved);
    assert_eq!(choice.address, format!("iroh:{saved}"));
}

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
    assert!(dir.path().join("sync/index.json").exists());

    // Another server's refusal is no removal.
    thingy.failed(Refusal::NotInvited.into());
    assert!(dir.path().join("sync/index.json").exists());

    let error = thingy.failed(Refusal::Revoked.into());
    assert!(matches!(error, DesktopError::Revoked), "{error:?}");
    assert!(!dir.path().join("sync").exists());
    assert!(thingy.chats().sessions().is_none());
}

#[tokio::test]
async fn a_key_removed_before_this_launch_leaves_no_chats() {
    let dir = TempDir::new().expect("a temp dir");
    keep_a_chat(&Chats::load(dir.path().join("sync")));
    fs::write(dir.path().join("state.json"), r#"{"link":"revoked"}"#).expect("the state");
    app(&dir, true).await;
    assert!(!dir.path().join("sync").exists());
}

#[tokio::test(start_paused = true)]
async fn a_kept_chat_shows_at_once_with_the_labels_fetched_before() {
    let dir = TempDir::new().expect("a temp dir");
    let thingy = app(&dir, true).await;
    thingy.set_link_state(LinkState::Linked);
    let id = keep_a_chat(thingy.chats());
    thingy.chats().keep_tool_details(
        id,
        ToolDetails {
            labels: HashMap::from([("c2".into(), "Searched mail".into())]),
            arguments: HashMap::new(),
        },
    );
    let started = Instant::now();

    let turns = thingy.history(id.to_string()).await.expect("the copy");

    assert_eq!(
        started.elapsed(),
        Duration::ZERO,
        "it waited for the server"
    );
    let shown = serde_json::to_string(&turns).expect("turns serialize");
    assert!(shown.contains("Searched mail"), "{shown}");
}
