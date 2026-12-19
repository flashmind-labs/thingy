use super::*;

fn command(script: &str) -> tokio::process::Command {
    let mut command = tokio::process::Command::new("/bin/sh");
    command.args(["-c", script]);
    command
}

#[tokio::test]
async fn a_session_belongs_to_its_owner() {
    let sessions = Sessions::new(IDLE);
    let (number, _) = sessions
        .start("chat-a", command("sleep 30"), "sleep 30", "")
        .unwrap();

    assert!(sessions.get(&"chat-a", number).is_some());
    assert!(sessions.get(&"chat-b", number).is_none());
    assert!(!sessions.stop(&"chat-b", number));
    assert!(sessions.stop(&"chat-a", number));
    assert!(sessions.get(&"chat-a", number).is_none());
}

#[tokio::test]
async fn numbers_are_not_reused() {
    let sessions = Sessions::new(IDLE);
    let (first, _) = sessions.start(1, command("true"), "true", "").unwrap();
    sessions.stop(&1, first);
    let (second, _) = sessions.start(1, command("true"), "true", "").unwrap();

    assert_ne!(first, second);
}

#[tokio::test]
async fn stop_all_stops_only_the_owners_sessions() {
    let sessions = Sessions::new(IDLE);
    let (mine, _) = sessions.start(1, command("sleep 30"), "", "").unwrap();
    let (theirs, _) = sessions.start(2, command("sleep 30"), "", "").unwrap();

    sessions.stop_all(&1);

    assert!(sessions.get(&1, mine).is_none());
    assert!(sessions.get(&2, theirs).is_some());
    sessions.stop_all(&2);
}

#[tokio::test]
async fn idle_sessions_are_stopped() {
    let sessions = Sessions::new(IDLE);
    let (number, session) = sessions.start(1, command("sleep 30"), "", "").unwrap();

    sessions.reap_idle(Duration::ZERO);

    assert!(sessions.get(&1, number).is_none());
    let output = session.read(Duration::from_secs(5), &[]).await;
    assert!(output.ended.is_some());
}

#[tokio::test]
async fn secrets_come_from_the_owners_sessions() {
    let sessions = Sessions::new(IDLE);
    let (_, session) = sessions
        .start(1, command("cat > /dev/null"), "", "")
        .unwrap();
    session
        .write_secret(SecretString::from("abc123"))
        .await
        .unwrap();

    assert_eq!(sessions.secrets(|owner| *owner == 1).len(), 1);
    assert!(sessions.secrets(|owner| *owner == 2).is_empty());
    sessions.stop_all(&1);
}
