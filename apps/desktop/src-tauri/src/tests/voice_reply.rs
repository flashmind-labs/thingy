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

#[test]
fn live_mode_goes_on_in_the_chat_on_screen_or_a_recent_live_one() {
    let now = SystemTime::now();
    let (viewed, last_chat) = (Uuid::new_v4(), Uuid::new_v4());
    let used = |ago: Duration| {
        Some(LiveUse {
            chat: last_chat,
            at: now - ago,
        })
    };
    let minutes = |n: u64| Duration::from_secs(n * 60);

    // The chat on screen wins over a recent live chat.
    assert_eq!(
        start_chat(Some(viewed), used(minutes(1)), now),
        Some(viewed)
    );
    assert_eq!(start_chat(Some(viewed), None, now), Some(viewed));
    // Nothing on screen: the live chat goes on for 30 minutes.
    assert_eq!(start_chat(None, used(minutes(5)), now), Some(last_chat));
    assert_eq!(start_chat(None, used(minutes(30)), now), Some(last_chat));
    // After that, or never used, a new chat.
    assert_eq!(start_chat(None, used(minutes(31)), now), None);
    assert_eq!(start_chat(None, None, now), None);
    // A clock set back counts as long ago.
    let ahead = Some(LiveUse {
        chat: last_chat,
        at: now + minutes(5),
    });
    assert_eq!(start_chat(None, ahead, now), None);
}
