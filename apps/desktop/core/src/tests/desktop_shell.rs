use super::*;
use std::time::Instant;

const SH: [&str; 2] = ["/bin/sh", "-c"];

fn ran(reply: Reply) -> CommandRun {
    match reply {
        Reply::Ran(run) => run,
        other => panic!("expected Ran, got {other:?}"),
    }
}

#[tokio::test]
async fn a_command_gives_its_exit_code_and_both_streams() {
    let dir = tempfile::tempdir().unwrap();
    let run = ran(run_with(&SH, "pwd; echo oops >&2; exit 3", Some(dir.path()), 10, &[]).await);

    assert_eq!(run.exit_code, Some(3));
    assert!(!run.timed_out);
    assert_eq!(
        Path::new(&run.stdout).canonicalize().unwrap(),
        dir.path().canonicalize().unwrap()
    );
    assert_eq!(run.stderr, "oops");
}

#[tokio::test]
async fn a_command_out_of_time_is_killed_with_what_it_started() {
    let started = Instant::now();
    let run = ran(run_with(&SH, "echo begun; sleep 30 & sleep 30; wait", None, 1, &[]).await);

    assert!(run.timed_out);
    assert_eq!(run.exit_code, None);
    assert_eq!(run.stdout, "begun");
    // The background sleep held the output too: it went with the group.
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn long_output_keeps_its_end() {
    let run = ran(run_with(&SH, "seq 1 100000", None, 10, &[]).await);

    assert!(run.stdout.starts_with("..."));
    assert!(run.stdout.ends_with("\n100000"));
    assert!(run.stdout.len() <= MAX_OUTPUT + 3);
}

#[tokio::test]
async fn what_the_profile_prints_before_the_command_is_dropped() {
    // A shell whose profile is noisy on both streams, then runs the script.
    let noisy = [
        "/bin/sh",
        "-c",
        r#"echo welcome; echo warning >&2; eval "$0""#,
    ];
    let run = ran(run_with(&noisy, "echo out; echo err >&2", None, 10, &[]).await);

    assert_eq!(run.stdout, "out");
    assert_eq!(run.stderr, "err");
}
