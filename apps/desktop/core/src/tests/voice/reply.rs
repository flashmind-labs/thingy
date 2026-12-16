use super::*;

#[test]
fn a_reply_that_failed_or_never_started_is_not_ok() {
    let done = |status: &str| Outcome {
        started: true,
        status: Some(status.into()),
        ..Outcome::default()
    };
    assert!(done("completed").ok());
    assert!(done("cancelled").ok());
    assert!(done("waiting").ok() && done("waiting").waits());
    assert!(!done("timed_out").ok());
    let errored = Outcome {
        failed: Some(Failure::Lost("internal error".into())),
        ..done("completed")
    };
    assert!(!errored.ok());
    // A stream that ended with neither a status nor an error.
    assert!(!Outcome::default().ok());
}

#[test]
fn a_reply_is_repeated_sentence_by_sentence() {
    assert_eq!(
        sentences("Two emails need a reply. Alex asks about Thursday."),
        vec!["Two emails need a reply.", "Alex asks about Thursday."]
    );
    assert!(sentences("  ").is_empty());
}

#[test]
fn a_chat_made_for_a_message_that_has_not_started_is_never_shown() {
    let (old, made) = (Uuid::new_v4(), Uuid::new_v4());
    // Sent from a chat the server has: the new one is shown once its run
    // started, and the old one until then.
    assert_eq!(known_chat(Some(made), Some(old), Some(made)), Some(old));
    assert_eq!(known_chat(Some(made), Some(old), None), Some(made));
    // Sent from an empty bar: there is no chat to show yet.
    assert_eq!(known_chat(Some(made), None, Some(made)), None);
    assert_eq!(known_chat(Some(made), Some(made), Some(made)), None);
    assert_eq!(known_chat(Some(old), Some(old), None), Some(old));
}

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
