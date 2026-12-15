use super::*;
use crate::apps::permissions::lookup;

#[test]
fn a_call_reads_its_command_folder_and_timeout() {
    assert_eq!(
        Call::try_from(&json!({"command": " ls -la ", "cwd": "~/work", "timeout_secs": 30})),
        Ok(Call {
            command: "ls -la".into(),
            cwd: Some("~/work".into()),
            timeout_secs: 30,
        })
    );

    let bare = Call::try_from(&json!({"command": "pwd", "cwd": ""})).unwrap();
    assert_eq!(bare.cwd, None);
    assert_eq!(bare.timeout_secs, DEFAULT_TIMEOUT_SECS);

    let long = Call::try_from(&json!({"command": "make", "timeout_secs": 100_000})).unwrap();
    assert_eq!(long.timeout_secs, COMMAND_TIMEOUT_MAX_SECS);

    assert!(Call::try_from(&json!({"command": "  "})).is_err());
    assert!(Call::try_from(&json!({})).is_err());
}

#[test]
fn the_model_reads_how_it_ended_and_both_streams() {
    let run = CommandRun {
        exit_code: Some(2),
        stdout: String::new(),
        stderr: "ls: nope: No such file or directory".into(),
        timed_out: false,
    };
    assert_eq!(
        report(&run),
        "Exit code 2.\nstdout: (nothing)\nstderr:\nls: nope: No such file or directory"
    );

    let late = CommandRun {
        timed_out: true,
        exit_code: None,
        ..run
    };
    assert!(report(&late).starts_with("It ran out of time"));
}

/// Always or a turn's Mac allow must never cover a command: only
/// `ASKS_BEFORE_RUNNING` decides whether it asks.
#[test]
fn commands_are_not_under_the_rules() {
    assert!(lookup(NAME).is_none());
}

#[test]
fn the_card_shows_the_command_and_its_folder() {
    let call = Call::try_from(&json!({"command": "brew upgrade", "cwd": "/tmp"})).unwrap();
    let card = call.card();
    let shown: Vec<(&str, &str)> = card
        .fields
        .iter()
        .map(|field| (field.label.as_str(), field.value.as_str()))
        .collect();

    assert!(!card.action.starts_with("install "));
    assert_eq!(shown, [("Runs", "brew upgrade"), ("In", "/tmp")]);
}
