use super::*;

#[tokio::test]
async fn a_command_runs_with_only_its_own_environment() {
    let cancel = CancellationToken::new();
    let dir = std::env::temp_dir();
    let run = run_with(
        &["/bin/bash", "-c"],
        "echo \"[$THINGY_TEST_DATABASE_URL][$CARGO]\"; echo $NO_COLOR; pwd; echo oops >&2; exit 3",
        Some(&dir),
        10,
        &[],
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
        &[],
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
async fn a_stopped_turn_stops_the_command() {
    let cancel = CancellationToken::new();
    cancel.cancel();
    let ran = run_with(
        &["/bin/bash", "-c"],
        "sleep 30",
        Some(Path::new("/")),
        60,
        &[],
        &cancel,
    )
    .await;

    assert_eq!(ran, Err(Stopped::Cancelled));
}
