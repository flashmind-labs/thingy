use super::*;

#[cfg(windows)]
#[test]
fn windows_tools_use_native_paths_and_the_user_profile() {
    let tools = PathBuf::from(r"C:\Tools");
    let home = PathBuf::from(r"C:\Profile");
    let path = env::join_paths([tools.as_path(), Path::new("relative")]).expect("test PATH");
    assert_eq!(
        tool_dirs(&path, Some(&home)),
        vec![tools, home.join(".local/bin")]
    );
}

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
