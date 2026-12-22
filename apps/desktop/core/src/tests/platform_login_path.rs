use super::*;

#[test]
fn the_path_is_read_past_what_rc_files_print() {
    let out = format!("welcome back\n{MARK}/opt/homebrew/bin:/usr/bin{MARK}");
    assert_eq!(parse(&out).as_deref(), Some("/opt/homebrew/bin:/usr/bin"));
    assert_eq!(parse("no marks here"), None);
    assert_eq!(parse(&format!("{MARK}{MARK}")), None);
}
