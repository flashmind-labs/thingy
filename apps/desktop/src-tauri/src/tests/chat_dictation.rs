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
