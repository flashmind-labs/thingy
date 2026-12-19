use super::*;
use crate::apps::permissions::lookup;

#[test]
fn a_call_reads_its_command_folder_and_timeout() {
    assert_eq!(
        Call::try_from(
            &json!({"command": " apt-get install -y jq ", "cwd": "site", "timeout_secs": 60})
        ),
        Ok(Call {
            command: "apt-get install -y jq".into(),
            cwd: Some("site".into()),
            timeout_secs: 60,
        })
    );

    let long = Call::try_from(&json!({"command": "make", "timeout_secs": 100_000})).unwrap();
    assert_eq!(long.timeout_secs, COMMAND_TIMEOUT_MAX_SECS);
    assert!(Call::try_from(&json!({"cwd": "/tmp"})).is_err());
}

#[test]
fn commands_run_in_the_workspace_unless_told_otherwise() {
    assert_eq!(folder(None), Path::new(WORKSPACE));
    assert_eq!(
        folder(Some(Path::new("site"))),
        Path::new("/data/workspace/site")
    );
    assert_eq!(folder(Some(Path::new("/etc"))), Path::new("/etc"));
    assert_eq!(
        folder(Some(Path::new("~/.cache"))),
        Path::new("/root/.cache")
    );
}

#[test]
fn the_environment_holds_nothing_of_the_servers() {
    let names: Vec<&str> = command_env().iter().map(|(name, _)| *name).collect();

    assert_eq!(
        names,
        [
            "PATH",
            "HOME",
            "USER",
            "LOGNAME",
            "LANG",
            "TERM",
            "NO_COLOR",
            "DEBIAN_FRONTEND",
            "NPM_CONFIG_PREFIX",
            "AGENT_BROWSER_EXECUTABLE_PATH",
            "UV_TOOL_DIR",
            "UV_TOOL_BIN_DIR",
            "UV_PYTHON_INSTALL_DIR",
            "UV_CACHE_DIR",
            "BUN_INSTALL",
        ]
    );
}

/// Like the Mac's commands, these are outside the user's rules.
#[test]
fn commands_are_not_under_the_rules() {
    assert!(lookup(NAME).is_none());
}

#[test]
fn a_long_stream_keeps_its_end() {
    let mut tail = Tail::default();
    tail.push(&vec![b'a'; 3 * MAX_OUTPUT]);
    tail.push(b"last line\n");
    let text = tail.text();

    assert!(text.starts_with("..."));
    assert!(text.ends_with("last line"));
    assert_eq!(text.len(), 3 + MAX_OUTPUT);
}

#[tokio::test]
async fn a_command_runs_with_only_its_own_environment() {
    let cancel = CancellationToken::new();
    let dir = std::env::temp_dir();
    let run = run_with(
        &["/bin/bash", "-c"],
        "echo \"[$THINGY_TEST_DATABASE_URL][$CARGO]\"; echo $NO_COLOR; pwd; echo oops >&2; exit 3",
        Some(&dir),
        10,
        &cancel,
    )
    .await
    .unwrap();

    assert_eq!(run.exit_code, Some(3));
    assert!(!run.timed_out);
    assert_eq!(
        run.stdout,
        format!("[][]\n1\n{}", dir.canonicalize().unwrap().display())
    );
    assert_eq!(run.stderr, "oops");
}

#[tokio::test]
async fn running_out_of_time_kills_the_whole_group() {
    let cancel = CancellationToken::new();
    let marker = std::env::temp_dir().join(format!("server-shell-{}", std::process::id()));
    let command = format!("(sleep 3; touch {}) & sleep 30", marker.display());
    let run = run_with(
        &["/bin/bash", "-c"],
        &command,
        Some(Path::new("/")),
        1,
        &cancel,
    )
    .await
    .unwrap();

    assert!(run.timed_out);
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(
        !marker.exists(),
        "the background child outlived the timeout"
    );
}

#[tokio::test]
async fn a_finished_command_leaves_what_it_detached_running() {
    let cancel = CancellationToken::new();
    let marker = std::env::temp_dir().join(format!("server-shell-bg-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    let command = format!(
        "setsid nohup bash -c 'sleep 1; touch {}' >/dev/null 2>&1 &",
        marker.display()
    );
    let run = run_with(
        &["/bin/bash", "-c"],
        &command,
        Some(Path::new("/")),
        10,
        &cancel,
    )
    .await
    .unwrap();

    assert_eq!(run.exit_code, Some(0));
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(marker.exists(), "the detached process was killed");
    let _ = std::fs::remove_file(&marker);
}

#[tokio::test]
async fn a_stopped_turn_stops_the_command() {
    let cancel = CancellationToken::new();
    cancel.cancel();
    let ran = run_with(
        &["/bin/bash", "-c"],
        "sleep 30",
        Some(Path::new("/")),
        60,
        &cancel,
    )
    .await;

    assert_eq!(ran, Err(Stopped::Cancelled));
}
