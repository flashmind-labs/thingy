use super::*;

#[test]
fn types_words_as_they_come_holding_back_the_last() {
    let mut dictation = Dictation::default();
    assert_eq!(dictation.update("type hello", false), None);
    assert_eq!(
        dictation.update("type hello there", false),
        Some("hello".into())
    );
    assert_eq!(
        dictation.update("type hello there how are", false),
        Some(" there how".into())
    );
    // Nothing new until another word comes.
    assert_eq!(dictation.update("type hello there how are", false), None);
    assert_eq!(
        dictation.update("type hello there how are you?", true),
        Some(" are you?".into())
    );
    assert_eq!(
        dictation.update("type hello there how are you?", true),
        None
    );
}

#[test]
fn a_short_phrase_types_whole_once_it_ends() {
    let mut dictation = Dictation::default();
    assert_eq!(dictation.update("Dictate thanks", false), None);
    assert!(!dictation.started());
    assert_eq!(
        dictation.update("Dictate thanks", true),
        Some("thanks".into())
    );
    assert!(dictation.started());
}

#[test]
fn tasks_and_quotes_are_not_dictation() {
    assert!(dictates("please type see you at five"));
    assert!(dictates("Can you dictate meeting notes for today"));
    assert!(!dictates("type a reply to Anna"));
    assert!(!dictates("type the date"));
    assert!(!dictates("type \"hello\""));
    assert!(!dictates("type hello and press return"));
    assert!(!dictates("open notes and type hello"));
    assert!(!dictates("typewriter sounds"));
}
