use super::*;

#[test]
fn an_old_servers_words_read_as_settled() {
    assert_eq!(
        dictation(Transcription::Delta { text: "hi".into() }),
        Dictation::Words { text: "hi".into() }
    );
    assert_eq!(
        dictation(Transcription::Done { text: "hi".into() }),
        Dictation::Done { text: "hi".into() }
    );
    assert_eq!(
        dictation(Transcription::Unavailable {}),
        Dictation::Unavailable {}
    );
}

#[test]
fn a_busy_server_says_so() {
    let busy = DesktopError::Api(ApiError::Conflict {
        message: "too many".into(),
    });
    assert_eq!(opening_failed(&busy), BUSY);
    assert_ne!(opening_failed(&DesktopError::NoServer), BUSY);
}

#[test]
fn events_reach_the_window_by_kind() {
    let words =
        serde_json::to_value(DictationEvent::Words { text: "hi".into() }).expect("serializes");
    assert_eq!(words, serde_json::json!({"kind": "words", "text": "hi"}));
    let failed = serde_json::to_value(DictationEvent::Failed {
        message: NOT_SET_UP.into(),
    })
    .expect("serializes");
    assert_eq!(failed["kind"], "failed");
}
