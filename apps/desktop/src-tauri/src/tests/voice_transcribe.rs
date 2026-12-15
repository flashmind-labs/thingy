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
    assert!(silent("", true, 0));
    assert!(silent("  ", true, 0));
    // Someone who said nothing into a working microphone.
    assert!(!silent("", true, 40));
    assert!(!silent("hello", true, 0));
    // A microphone that gave nothing yet, such as while macOS asks for it.
    assert!(!silent("", false, 0));
}

#[test]
fn words_still_being_heard_show_while_the_user_may_talk() {
    // Live mode listens while Thingy works too, so they show then.
    assert!(super::super::control::hearing(Phase::Listening));
    assert!(super::super::control::hearing(Phase::Holding));
    assert!(super::super::control::hearing(Phase::Thinking));
    assert!(super::super::control::hearing(Phase::Waiting));
    // While it speaks they would mostly be its own voice.
    assert!(!super::super::control::hearing(Phase::Speaking));
}

#[test]
fn words_kept_as_the_guess_grows_are_steady() {
    assert_eq!(steady("", " open my"), "");
    assert_eq!(steady(" open my", " open my git"), " open my ");
    assert_eq!(steady(" open m", " open my git"), " open ");
    assert_eq!(steady(" open my git", " open my github notif"), " open my ");
    assert_eq!(
        steady(" open my github", " open my github notif"),
        " open my github "
    );
    assert_eq!(steady(" open my github", " open the github"), " open ");
    assert_eq!(steady(" open", " open"), "");
    assert_eq!(steady("héllo wörld", "héllo wörld again"), "héllo wörld ");
}
