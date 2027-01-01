use super::*;
use std::path::Path;
use tempfile::TempDir;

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
