#![cfg(unix)]

use secrecy::{ExposeSecret, SecretString};
use std::time::Duration;
use thingy_terminal::Session;
use tokio::time::timeout;

/// More than a terminal takes while its command reads nothing.
const UNREAD_BYTES: usize = 1024 * 1024;

#[tokio::test]
async fn a_secret_is_hidden_from_before_it_is_typed() {
    let mut command = tokio::process::Command::new("sh");
    command.args(["-c", "stty raw; echo ready; exec sleep 30"]);
    let session = Session::start(command, "sleep", "").unwrap();
    let ready = session.read(Duration::from_secs(4), &[]).await;
    assert!(ready.text.contains("ready"), "{ready:?}");

    let secret = SecretString::from("s".repeat(UNREAD_BYTES));
    let typing = session.write_secret(secret.clone());
    assert!(
        timeout(Duration::from_millis(100), typing).await.is_err(),
        "it is still being typed"
    );

    let kept = session.secrets();
    assert_eq!(kept.len(), 1, "reads hide it already");
    assert_eq!(kept[0].expose_secret(), secret.expose_secret());
}
