use super::*;

fn turn(words: &str) -> Turn {
    let mut t = Turn::default();
    t.hear(words);
    t
}

#[test]
fn a_phrase_that_is_a_command_is_taken_out() {
    let mut t = turn("Book a table for four.");
    assert_eq!(t.close(), Closed::Kept);
    t.hear(" Stop.");
    assert_eq!(t.close(), Closed::Command(Command::Stop));
    assert_eq!(t.text(), "Book a table for four.");
}

#[test]
fn a_send_at_the_end_is_not_part_of_the_text() {
    let mut t = turn("Buy milk, send.");
    assert!(t.ends_in_send());
    assert_eq!(t.text(), "Buy milk");
    assert_eq!(t.close(), Closed::Command(Command::Send));
    assert_eq!(t.text(), "Buy milk");
}
