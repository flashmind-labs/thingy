use super::*;
use crate::MARK;
use base64::{Engine, engine::general_purpose::STANDARD};

fn shell(script: &str) -> tokio::process::Command {
    let mut command = tokio::process::Command::new("/bin/sh");
    command.args(["-c", script]).env("TERM", "dumb");
    command
}

const WAIT: Duration = Duration::from_secs(5);

/// Reads until `done` holds for everything read so far, or the session ends.
async fn read_until(session: &Session, done: impl Fn(&str) -> bool) -> (String, Option<Ended>) {
    let mut all = String::new();

    for _ in 0..20 {
        let output = session.read(WAIT, &[]).await;
        all.push_str(&output.text);

        if done(&all) || output.ended.is_some() {
            return (all, output.ended);
        }
    }

    (all, None)
}

#[tokio::test]
async fn a_line_typed_in_is_read_by_the_command() {
    let session = Session::start(
        shell(r#"printf 'name? '; read -r name; echo "got ${#name} chars"; exit 3"#),
        "ask",
        "",
    )
    .unwrap();

    let (asked, _) = read_until(&session, |text| text.contains("name?")).await;
    assert!(asked.contains("name?"), "{asked:?}");
    session.write_line("abcd").await.unwrap();

    let (said, ended) = read_until(&session, |_| false).await;
    assert!(said.contains("got 4 chars"), "{said:?}");
    assert_eq!(ended, Some(Ended::Exited(3)));
    assert!(!session.running());
}

#[tokio::test]
async fn a_secret_printed_back_by_cat_is_hidden() {
    let session = Session::start(shell("cat"), "cat", "").unwrap();
    let secret = "correct-horse-42";

    let chars = session
        .write_secret(SecretString::from(secret))
        .await
        .unwrap();
    assert_eq!(chars, secret.chars().count());

    let (said, _) = read_until(&session, |text| text.contains(MARK)).await;
    assert!(said.contains(MARK), "{said:?}");
    assert!(!said.contains(secret), "{said:?}");
    session.stop();
}

#[tokio::test]
async fn a_secret_printed_back_in_base64_is_hidden() {
    let session = Session::start(
        shell("read -r line; printf %s \"$line\" | base64; sleep 5"),
        "b64",
        "",
    )
    .unwrap();
    let secret = "tr0ub4dor&3";

    session
        .write_secret(SecretString::from(secret))
        .await
        .unwrap();

    let (said, _) = read_until(&session, |text| text.contains(MARK)).await;
    assert!(said.contains(MARK), "{said:?}");
    assert!(!said.contains(&STANDARD.encode(secret)), "{said:?}");
    assert!(!said.contains(secret), "{said:?}");
    session.stop();
}

#[tokio::test]
async fn the_terminal_does_not_echo_a_secret() {
    // `read` keeps the terminal's echo; the secret must still not show.
    let session = Session::start(
        shell("read -r line; echo \"len ${#line}\"; sleep 5"),
        "read",
        "",
    )
    .unwrap();
    let secret = "zz-not-echoed";

    session
        .write_secret(SecretString::from(secret))
        .await
        .unwrap();

    let (said, _) = read_until(&session, |text| text.contains("len")).await;
    assert!(said.contains(&format!("len {}", secret.len())), "{said:?}");
    assert!(!said.contains(secret), "{said:?}");
    assert!(!said.contains(MARK), "echo was on: {said:?}");
    session.stop();
}

#[tokio::test]
async fn secrets_of_other_sessions_are_hidden_too() {
    let session = Session::start(shell("echo other-secret; sleep 5"), "echo", "").unwrap();
    let others = [SecretString::from("other-secret")];

    let output = session.read(WAIT, &others).await;
    assert_eq!(output.text.trim(), MARK);
    session.stop();
}

#[tokio::test]
async fn stopping_kills_the_command() {
    let session = Session::start(shell("sleep 60"), "sleep", "").unwrap();
    session.stop();

    let output = session.read(WAIT, &[]).await;
    assert_eq!(output.ended, Some(Ended::Killed));
}
