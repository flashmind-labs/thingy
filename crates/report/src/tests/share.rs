use super::*;

#[test]
fn an_oversized_log_keeps_its_newest_lines() {
    let mut log = String::new();
    let mut n = 0u32;

    while log.len() < 2 * MAX_LOG {
        log.push_str(&format!("line {n} of the log\n"));
        n += 1;
    }

    let last = format!("line {} of the log\n", n - 1);
    let cut = newest_lines(log, MAX_LOG);
    assert!(cut.len() <= MAX_LOG, "{}", cut.len());
    assert!(cut.len() > MAX_LOG - 64, "{}", cut.len());
    assert!(cut.starts_with("line "), "{:?}", &cut[..20]);
    assert!(cut.ends_with(&last));
}

#[test]
fn a_log_that_fits_is_kept_whole() {
    assert_eq!(newest_lines("one\ntwo\n".to_owned(), MAX_LOG), "one\ntwo\n");
}
