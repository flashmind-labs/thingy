use super::notes::parse_notes;
use super::*;
use crate::apps::feeds::mail::Mailbox;

#[test]
fn only_the_last_read_to_end_condenses() {
    let claim = |source| Claim::take_id("release-last-test".into(), source).unwrap();
    let gmail = claim(Source::Mail(Mailbox::Gmail));
    let calendar = claim(Source::Calendar(Calendar::Google));
    assert!(!gmail.release_last());
    assert!(calendar.release_last());
    assert!(!running().iter().any(|(id, _)| id == "release-last-test"));
}

#[test]
fn a_cut_off_answer_keeps_its_whole_notes() {
    let notes = parse_notes(
            "{\"notes\": [{\"note\": \"Flew to Tokyo.\"}, {\"note\": \"Speaks Spanish.\"}, {\"date\": \"2024-",
        )
        .unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[1].text, "Speaks Spanish.");
    assert!(parse_notes("{\"notes\": [{\"note\": \"Fle").is_err());
}

#[test]
fn an_unfinished_read_waits_a_day_after_it_started() {
    let now = Utc::now();
    let read = |attempted: Option<TimeDelta>, finished| ProfileRead {
        read_before: None,
        finished,
        attempted_at: attempted.map(|ago| now - ago),
    };
    assert!(due(&read(None, false), now));
    assert!(!due(&read(Some(TimeDelta::minutes(5)), false), now));
    assert!(!due(&read(Some(TimeDelta::hours(23)), false), now));
    assert!(due(&read(Some(TimeDelta::hours(25)), false), now));
    assert!(!due(&read(None, true), now));
    assert!(!due(&read(Some(TimeDelta::days(3)), true), now));
}

#[test]
fn cut_off_facts_keep_the_whole_ones() {
    let facts = condense::parse_facts(
        "{\"facts\": [{\"content\": \"Lives in Lisbon.\"}, {\"content\": \"Runs on Sundays.\", \"evidence\": \"Str",
    )
    .unwrap();
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].content, "Lives in Lisbon.");
    assert!(condense::parse_facts("{\"facts\": [{\"content\": \"Liv").is_err());
}
