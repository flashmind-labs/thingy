use super::*;
use crate::{
    apps::rayfish::tests::{FakeInstall, fake_install, joined},
    store::TestDb,
};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn said<T: std::fmt::Debug>(result: Result<T, ApiError>) -> String {
    format!("{:?}", result.unwrap_err())
}

#[tokio::test]
async fn a_server_without_rayfish_says_so() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");

    let state = user.rayfish_state().await;
    assert!(state.unavailable.is_some());
    assert!(said(user.create_rayfish_network("home").await).contains("not part of this server"));
}

#[tokio::test]
async fn a_blank_or_long_network_name_is_refused() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");

    for name in [" \n", &"x".repeat(61)] {
        assert!(said(user.create_rayfish_network(name).await).contains("1 to 60 characters"));
    }
}

/// One user on a server whose fake Rayfish has a network called home.
async fn on_home(db: &TestDb, name: &str) -> (Arc<User>, FakeInstall) {
    let fake = fake_install(name, joined());
    let store = db.store().await.unwrap();
    let user = User::for_test_on(store, name, Some(fake.install.clone()));
    tokio::spawn(user.rayfish.clone().run(user.stopped.clone()));
    (user, fake)
}

#[tokio::test]
async fn each_user_has_a_folder_and_process_of_their_own() {
    let db = TestDb::new().await.unwrap();
    let (alice, at_alice) = on_home(&db, "alice").await;
    assert_eq!(alice.rayfish_state().await.networks.len(), 1);

    // The same server, another user: nothing of alice's is theirs.
    let store = db.store().await.unwrap();
    let bob = User::for_test_on(store, "bob", Some(at_alice.install.clone()));
    let stopped = CancellationToken::new();
    tokio::spawn(bob.rayfish.clone().run(stopped.clone()));
    assert!(bob.rayfish_state().await.unavailable.is_some());

    let dir = at_alice.install.root.join("bob");
    assert!(dir.join("pid").exists());
    assert_ne!(
        std::fs::read(dir.join("pid")).unwrap(),
        std::fs::read(at_alice.dir.join("pid")).unwrap()
    );
    stopped.cancel();
    bob.rayfish.ended().await;
}

#[tokio::test]
async fn stopping_a_user_ends_their_process() {
    let db = TestDb::new().await.unwrap();
    let (user, fake) = on_home(&db, "alice").await;
    user.rayfish_state().await;
    let pid = std::fs::read_to_string(fake.dir.join("pid")).unwrap();
    let process = std::path::PathBuf::from(format!("/proc/{}", pid.trim()));
    assert!(process.exists());

    user.stop();
    user.rayfish.ended().await;
    assert!(!process.exists());
}
