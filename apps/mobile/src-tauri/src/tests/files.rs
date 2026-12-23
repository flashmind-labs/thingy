use super::*;

#[test]
fn a_file_stays_in_its_folder_whatever_its_name() {
    assert_eq!(file_name("Landa.zip"), "Landa.zip");
    assert_eq!(file_name("../../etc/passwd"), "_.._etc_passwd");
    assert_eq!(file_name("a/b\\c\n.pdf"), "a_b_c_.pdf");
    assert_eq!(file_name(".."), "file");
    assert_eq!(file_name("  "), "file");
    assert_eq!(file_name(&"x".repeat(500)).len(), 120);
}

#[test]
fn an_id_is_no_path() {
    assert!(file_id("0b0c5a3e-0000-4000-8000-000000000000"));
    assert!(!file_id(""));
    assert!(!file_id("../secret"));
}
