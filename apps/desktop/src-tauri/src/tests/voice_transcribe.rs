use super::*;

#[test]
fn a_busy_server_is_told_apart() {
    assert!(busy(Some(&ApiError::Conflict {
        message: "live transcriptions busy".into()
    })));
    assert!(!busy(Some(&ApiError::Internal {})));
    assert!(!busy(None));
}

#[test]
fn only_a_silent_microphone_with_no_words_heard_nothing() {
    assert!(silent("", 0));
    assert!(silent("  ", 0));
    // Someone who said nothing into a working microphone.
    assert!(!silent("", 40));
    assert!(!silent("hello", 0));
}
