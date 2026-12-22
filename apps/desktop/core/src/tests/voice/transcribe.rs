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
