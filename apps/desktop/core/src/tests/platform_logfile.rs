use super::{FILES_KEPT, appender, window_in};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .expect("read log directory")
        .map(|entry| entry.expect("log entry").path())
        .collect();
    files.sort();
    files
}

#[test]
fn daily_appender_uses_dated_files_and_keeps_three() {
    let dir = env::temp_dir().join(format!("thingy-log-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("create log directory");

    for day in 1..=4 {
        fs::write(dir.join(format!("thingy.2000-01-{day:02}.log")), "old\n").expect("old log");
    }

    let mut writer = appender(&dir).expect("create appender");
    writer.write_all(b"today\n").expect("write log");
    writer.flush().expect("flush log");
    let kept = files(&dir);
    assert_eq!(kept.len(), FILES_KEPT);
    assert_eq!(
        fs::read_to_string(&kept[2]).expect("current log"),
        "today\n"
    );
    drop(writer);
    fs::remove_dir_all(&dir).expect("remove log directory");
}

#[test]
fn the_window_holds_the_lines_since_a_time_and_what_continues_them() {
    let dir = tempfile::tempdir().expect("a temp dir");
    fs::write(
        dir.path().join("thingy.2000-01-01.log"),
        "2000-01-01T23:59:59.5Z  INFO old\n  its second line\n",
    )
    .expect("the first day");
    fs::write(
        dir.path().join("thingy.2000-01-02.log"),
        "2000-01-02T00:00:01.5Z  INFO new\n  continued\n2000-01-02T00:00:02Z  WARN newest\n",
    )
    .expect("the second day");
    fs::write(dir.path().join("other.txt"), "2000-01-02T00:00:03Z no\n").expect("another file");
    // 2000-01-02T00:00:00Z.
    let since = 946_771_200;
    let all = window_in(dir.path(), since, usize::MAX).expect("the log reads");
    assert_eq!(
        all,
        "2000-01-02T00:00:01.5Z  INFO new\n  continued\n2000-01-02T00:00:02Z  WARN newest\n"
    );
    let newest = window_in(dir.path(), since, 40).expect("the log reads");
    assert_eq!(newest, "2000-01-02T00:00:02Z  WARN newest\n");
    let whole = window_in(dir.path(), 0, usize::MAX).expect("the log reads");
    assert!(whole.starts_with("2000-01-01T23:59:59.5Z  INFO old\n  its second line\n"));
}
