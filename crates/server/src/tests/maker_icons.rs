use super::is_vendor;

#[test]
fn only_a_plain_path_segment_is_a_vendor() {
    assert!(is_vendor("mistralai"));
    assert!(is_vendor("meta-llama"));
    assert!(!is_vendor(""));
    assert!(!is_vendor(".."));
    assert!(!is_vendor("a/b"));
    assert!(!is_vendor("a?b"));
}
