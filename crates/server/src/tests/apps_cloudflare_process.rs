use super::*;
use std::path::Path;
use tempfile::TempDir;
use tokio::time::timeout;

/// A copy of the fake `cloudflared` in a folder of its own.
pub(crate) fn fake() -> (TempDir, Install) {
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join(PROGRAM);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/fake-cloudflared.sh");
    fs::copy(script, &binary).unwrap();
    (
        dir,
        Install {
            binary,
            run_as: None,
        },
    )
}

/// The process ids it had so far, once there are `count`.
pub(crate) async fn pids(dir: &Path, count: usize) -> Vec<u32> {
    let wait = async {
        loop {
            let pids = fs::read_to_string(dir.join("pids")).unwrap_or_default();
            let pids: Vec<u32> = pids.lines().map(|pid| pid.parse().unwrap()).collect();

            if pids.len() >= count {
                return pids;
            }

            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(10), wait).await.unwrap()
}

pub(crate) fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[tokio::test]
async fn it_comes_back_after_a_crash_and_stays_gone_after_a_stop() {
    let (dir, install) = fake();
    let runner = Runner::new(Some(install));
    runner.start(SecretString::from("run-token")).await;
    let first = pids(dir.path(), 1).await[0];

    let args = fs::read_to_string(dir.path().join("args")).unwrap();
    assert!(!args.contains("run-token"), "{args}");
    let token = fs::read_to_string(dir.path().join("token")).unwrap();
    assert_eq!(token.trim(), "run-token");

    let killed = std::process::Command::new("kill")
        .args(["-9", &first.to_string()])
        .status();
    assert!(killed.unwrap().success());
    let second = pids(dir.path(), 2).await[1];
    assert!(alive(second));

    runner.stop().await;
    assert!(!alive(second));
    assert!(runner.age().is_none());
}
