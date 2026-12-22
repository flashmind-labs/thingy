use super::*;

#[cfg(unix)]
#[test]
fn tools_are_looked_for_past_a_bare_path() {
    let dirs = tool_dirs(
        OsStr::new("/usr/bin:/bin:relative"),
        Some(Path::new("/home/me")),
    );
    let dirs: Vec<_> = dirs
        .iter()
        .map(|d| d.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        dirs,
        [
            "/usr/bin",
            "/bin",
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/home/me/.local/bin"
        ]
    );
    let once = tool_dirs(OsStr::new("/opt/homebrew/bin"), None);
    assert_eq!(once.len(), 2);
}
