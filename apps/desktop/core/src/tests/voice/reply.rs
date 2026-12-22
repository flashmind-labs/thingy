use super::*;

#[test]
fn a_failed_reply_says_the_servers_reason() {
    let told = Failure::Told("Out of model credits. Add credits at OpenRouter.".into());
    assert_eq!(
        failure_words(Some(&told)),
        "Out of model credits. Add credits at OpenRouter."
    );

    // A broken connection's error is for the log, not the user.
    let lost = Failure::Lost("error sending request for url".into());
    assert_eq!(failure_words(Some(&lost)), NO_ANSWER);
    assert_eq!(failure_words(Some(&Failure::Told(" ".into()))), NO_ANSWER);
    assert_eq!(failure_words(None), NO_ANSWER);
}
