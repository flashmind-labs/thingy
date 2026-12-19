use super::*;
use thingy_terminal::MARK;

fn session_read(reply: Reply) -> SessionRead {
    match reply {
        Reply::Session(read) => read,
        other => panic!("expected a session read, got {other:?}"),
    }
}

/// Reads session `number` after `all`, what was read already, until `done`
/// holds for all of it.
async fn read_until(number: u32, mut all: String, done: impl Fn(&str) -> bool) -> String {
    for _ in 0..20 {
        if done(&all) {
            break;
        }

        let read = session_read(read(number, 3000).await);
        all.push_str(&read.output);

        if !read.running {
            break;
        }
    }

    all
}

#[tokio::test]
async fn a_session_takes_a_line_and_a_secret_stays_hidden() {
    let started = session_read(
        start(
            r#"echo ready; read -r name; echo "hi $name"; read -r pw; echo "pw $pw"; sleep 30"#,
            None,
        )
        .await,
    );
    let number = started.session;
    assert!(started.running, "{started:?}");
    assert_eq!(
        describe(number).map(|(command, _)| command.contains("read -r name")),
        Some(true)
    );

    let ready = read_until(number, started.output, |text| text.contains("ready")).await;
    assert!(ready.contains("ready"), "{ready:?}");
    let typed = session_read(write(number, "ana").await).output;
    let said = read_until(number, typed, |text| text.contains("hi ana")).await;
    assert!(said.contains("hi ana"), "{said:?}");

    let secret = "mac-secret-9";
    assert_eq!(
        write_secret(number, SecretString::from(secret)).await,
        Ok(secret.len())
    );
    let said = read_until(number, String::new(), |text| text.contains("pw ")).await;
    assert!(said.contains(&format!("pw {MARK}")), "{said:?}");
    assert!(!said.contains(secret), "{said:?}");
    // Other commands' output hides it too.
    assert_eq!(scrub(format!("x {secret} y")), format!("x {MARK} y"));

    assert!(matches!(stop(number), Reply::Done { .. }));
    assert!(describe(number).is_none());
    assert!(matches!(read(number, 0).await, Reply::Failed { .. }));
    assert!(write_secret(number, SecretString::from("x")).await.is_err());
}
