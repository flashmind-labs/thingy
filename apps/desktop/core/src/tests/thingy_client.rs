use super::*;
use crate::{identity::load_or_create, link::LOCAL_SERVER};
use std::future::pending;
use tempfile::TempDir;
use tokio::time::{Instant, sleep};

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
        this_mac: Some(THIS_MAC.to_owned()),
        version: "0.1.0",
    });
    thingy
}

/// Where a server on this Mac would answer; nothing dials it here.
const THIS_MAC: &str =
    "iroh:3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29@127.0.0.1:4433";

#[tokio::test]
async fn a_request_only_a_server_answers_says_there_is_none() {
    let dir = TempDir::new().expect("a temp dir");
    let thingy = without_server(&dir).await;
    assert!(!thingy.has_server());
    // Linked or not, there is nothing to connect to.
    for link in [LinkState::Unlinked, LinkState::Linked, LinkState::Revoked] {
        thingy.set_link_state(link);
        let error = thingy.call(ListSessions {}).await.expect_err("no server");
        assert!(matches!(error, DesktopError::NoServer), "{error:?}");
    }

    assert!(matches!(
        thingy.link_offer("Studio").await,
        Err(DesktopError::NoServer)
    ));
    assert!(!thingy.has_login().await);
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
    let error = thingy
        .guest_call(ListSessions {})
        .await
        .expect_err("signed out");
    assert!(matches!(error, DesktopError::Unlinked), "{error:?}");
    assert!(!thingy.has_login().await);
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

#[tokio::test]
async fn what_waits_for_a_link_wakes_on_the_sign_in_alone() {
    let dir = TempDir::new().expect("a temp dir");
    let none = without_server(&dir).await;
    none.set_link_state(LinkState::Linked);
    let waited = tokio::time::timeout(Duration::from_millis(50), none.until_linked()).await;
    assert!(waited.is_err(), "with no server it never links");

    let dir = TempDir::new().expect("a temp dir");
    let thingy = app(&dir, true).await;
    let waiting = tokio::spawn({
        let thingy = thingy.clone();
        async move { thingy.until_linked().await }
    });
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished());

    thingy.set_link_state(LinkState::Linked);
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("it wakes on the link")
        .expect("it ends");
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

#[tokio::test(start_paused = true)]
async fn a_connect_inside_the_limit_is_kept() {
    let connect = async {
        sleep(CONNECT_TIMEOUT - Duration::from_secs(1)).await;
        Ok(7)
    };
    let connected = connect_in_time(connect, CONNECT_TIMEOUT).await;
    assert_eq!(connected.expect("it answered in time"), 7);
}

#[tokio::test(start_paused = true)]
async fn a_failed_connect_keeps_its_error() {
    let connect = async { Err::<(), _>(anyhow::anyhow!("no route to the server")) };
    let error = connect_in_time(connect, CONNECT_TIMEOUT).await.unwrap_err();
    assert_eq!(error.to_string(), "no route to the server");
}

#[tokio::test]
async fn chat_lists_and_search_are_empty_without_a_server() {
    let dir = TempDir::new().expect("a temp dir");
    let thingy = without_server(&dir).await;
    assert!(thingy.sessions().await.expect("local sessions").is_empty());
    assert!(
        thingy
            .search("example".to_owned())
            .await
            .expect("local search")
            .is_empty()
    );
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

#[test]
fn a_saved_address_is_used_unless_the_app_was_started_with_one() {
    let saved = "iroh:3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29"
        .parse::<AssistantAddress>()
        .expect("an address");
    let choice =
        link::server_choice(None, Some(&saved), Some(LOCAL_SERVER)).expect("an address is chosen");

    match std::env::var(SERVER_VARIABLE)
        .ok()
        .filter(|a| !a.trim().is_empty())
    {
        Some(started) => assert_eq!(choice.address, started),
        None => {
            assert_eq!(choice.address, saved.to_string());
            assert_eq!(choice.source, AddressSource::Saved);
        }
    }
}

#[tokio::test]
async fn the_server_on_this_mac_is_used_only_in_its_mode() {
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
        format!(r#"{{"link":"linked","assistant":"iroh:{saved}"}}"#),
    )
    .expect("the state is written");
    let remote = app(&dir, true).await;
    let choice = remote.address().expect("the saved address");
    assert_eq!(choice.source, AddressSource::Saved);
    assert_eq!(remote.server_mode(), ServerMode::Remote);
    drop(remote);

    fs::write(
        dir.path().join("state.json"),
        format!(r#"{{"link":"linked","server_mode":"this-mac","assistant":"iroh:{saved}"}}"#),
    )
    .expect("the state is written");
    let local = app(&dir, true).await;
    let choice = local.address().expect("the server on this Mac");
    assert_eq!(choice.source, AddressSource::ThisMac);
    assert_eq!(choice.address, THIS_MAC);

    // Back to the saved address, which stayed while it ran here.
    assert!(local.use_remote().expect("it switches"));
    let choice = local.address().expect("the saved address again");
    assert_eq!(choice.source, AddressSource::Saved);
    let saved = StateFile::new(dir.path().join("state.json")).load();
    assert_eq!(saved.server_mode, ServerMode::Remote);
}

#[tokio::test]
async fn going_back_to_a_server_with_no_saved_address_asks_for_one() {
    let dir = TempDir::new().expect("a temp dir");

    if std::env::var(SERVER_VARIABLE).is_ok_and(|a| !a.trim().is_empty()) {
        return;
    }

    fs::write(
        dir.path().join("state.json"),
        r#"{"link":"linked","server_mode":"this-mac"}"#,
    )
    .expect("the state is written");
    let thingy = app(&dir, true).await;
    assert!(thingy.use_remote().expect("it switches"));
    // The development build's own server stands in only at launch.
    assert_eq!(thingy.address(), None);
    assert_eq!(thingy.server_mode(), ServerMode::Remote);
}
