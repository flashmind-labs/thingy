use super::*;

#[tokio::test]
async fn a_command_runs_with_only_its_own_environment() {
    let cancel = CancellationToken::new();
    let dir = std::env::temp_dir();
    let (run, left) = run_with(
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
    assert!(left.is_none(), "nothing is left running");
}
