use super::*;

#[test]
fn masks_what_looks_like_a_secret() {
    assert_eq!(
        redact("mail ana@example.com, card 4111-1111-1111-1111 and code 482913."),
        "mail [email], card [number] and code [number]."
    );
    assert_eq!(
        redact("key sk-live-abcdef123456 token a1b2c3d4e5f6g7h8i9j0k1\nbye"),
        "key [secret] token [secret]\nbye"
    );
    assert_eq!(
        redact("Meeting on 2026-10-30 at 19:00 in room 12"),
        "Meeting on 2026-10-30 at 19:00 in room 12"
    );
    assert_eq!(redact("call +34600123456"), "call +[number]");
}

#[test]
fn keeps_known_kinds_within_what_was_read() {
    let answer = r#"```json
        {"findings": [
          {"kind": "correction", "summary": "Booked the wrong day; user said 123456789 is their code.",
           "steps": "1. Ask to book padel tomorrow", "cause": "prompt", "cause_detail": "dates",
           "fix": "Resolve relative dates first.", "area": "system prompt", "slug": "Relative dates",
           "first_seq": 1, "last_seq": 99},
          {"kind": "correction", "summary": "Same again", "area": "System Prompt", "slug": "relative-dates"},
          {"kind": "rant", "summary": "Not a kind", "slug": "x"},
          {"kind": "loop", "summary": "", "slug": "empty summary"},
          {"kind": "slow", "summary": "Took long", "cause": "weather", "slug": "slow search"}
        ]}
        ```"#;
    let checked = check(answer, 10, 20).unwrap();
    assert_eq!(checked.len(), 2);
    assert_eq!(
        checked[0].fingerprint,
        "correction:system-prompt:relative-dates"
    );
    assert_eq!((checked[0].first_seq, checked[0].last_seq), (10, 20));
    assert!(checked[0].summary.contains("[number]"));
    assert_eq!(checked[1].kind, FindingKind::Slow);
    assert_eq!(checked[1].cause, Cause::Other);
    assert!(check("no json", 1, 2).is_err());
}
