use super::*;

#[test]
fn a_whole_phrase_is_a_command() {
    assert_eq!(phrase_command("  STOP! "), Some(Command::Stop));
    assert_eq!(phrase_command("Send."), Some(Command::Send));
    assert_eq!(phrase_command("Send it"), Some(Command::Send));
    // Only those two: the rest are messages now.
    assert_eq!(phrase_command("Cancel."), None);
    assert_eq!(phrase_command("Scratch that"), None);
    assert_eq!(phrase_command("Bye"), None);
}

#[test]
fn a_command_inside_a_sentence_is_a_word() {
    assert_eq!(phrase_command("Stop the server on build-box"), None);
    assert_eq!(phrase_command("cancel my meeting tomorrow"), None);
    assert_eq!(phrase_command("I said stop"), None);
    assert_eq!(phrase_command("send the email to Ana"), None);
    assert_eq!(phrase_command(""), None);
    assert_eq!(phrase_command(" ... "), None);
}

#[test]
fn the_send_word_is_stripped() {
    assert_eq!(strip_send("Buy milk send"), "Buy milk");
    assert_eq!(strip_send("Buy milk, send."), "Buy milk");
    assert_eq!(
        strip_send("What is the weather? Send."),
        "What is the weather?"
    );
    assert_eq!(strip_send("Send"), "");
    assert_eq!(strip_send("Buy milk."), "Buy milk.");
}
