#![cfg(unix)]

use secrecy::{ExposeSecret, SecretString};
use std::time::Duration;
use thingy_terminal::{Lifeline, Session};
use tokio::time::timeout;

/// More than a terminal takes while its command reads nothing.
const UNREAD_BYTES: usize = 1024 * 1024;

#[tokio::test]
async fn a_secret_is_hidden_from_before_it_is_typed() {
    let mut command = tokio::process::Command::new("sh");
    // It reads nothing, and says when the echo goes off or on.
    let says_echo = r#"stty raw; echo ready; was=on
        while sleep 0.05; do
            case "$(stty -a)" in *" -echo "*) now=off ;; *) now=on ;; esac
            [ $now = $was ] || echo "echo $now"; was=$now
        done"#;
    command.args(["-c", says_echo]);
    let session = Session::start(command, "sh", "").unwrap();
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

    // Nobody waits for it any more, and the echo comes back all the same.
    let mut said = String::new();
    let back = async {
        while !said.contains("echo on") {
            said += &session.read(Duration::from_secs(1), &[]).await.text;
        }
    };
    let back = timeout(Duration::from_secs(4), back).await;
    assert!(back.is_ok(), "{said:?}");
    assert!(said.contains("echo off"), "{said:?}");
}

#[tokio::test]
async fn a_lifeline_is_held_until_what_a_command_left_behind_ends() {
    let folder = tempfile::tempdir().unwrap();
    let fifo = folder.path().join("fifo");
    let mut command = tokio::process::Command::new("sh");
    // It leaves a process in a session of its own, which waits to be written to.
    command
        .args([
            "-c",
            r#"mkfifo "$1"; setsid cat "$1" >/dev/null 2>&1 &"#,
            "sh",
        ])
        .arg(&fifo);
    let mut lifeline = Lifeline::attach(&mut command).unwrap();
    let mut shell = command.spawn().unwrap();
    drop(command);
    assert!(shell.wait().await.unwrap().success());
    assert!(
        timeout(Duration::from_millis(100), lifeline.released())
            .await
            .is_err(),
        "what it left still runs"
    );

    // `mkfifo` ran before the shell ended. Opening waits for `cat` to read.
    drop(
        tokio::fs::File::options()
            .write(true)
            .open(&fifo)
            .await
            .unwrap(),
    );
    let released = timeout(Duration::from_secs(4), lifeline.released()).await;
    assert!(released.is_ok(), "it ended");
}
