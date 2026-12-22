use super::*;

#[test]
fn parses_the_list() {
    let good = "Here you go:\n\
- Plan the weekend | Help me plan a relaxed weekend.\n\
- **Gym check-in** | Log today's workout.\n\n\
* Dinner idea | Suggest a quick dinner.\n\
1. Inbox | Summarize my unread email.\n\
- Extra | One more than needed.";
    let now = singapore("2026-10-04T22:00:00+08:00");
    let parsed = parse(good, &now).unwrap();
    let titles: Vec<_> = parsed
        .suggestions
        .iter()
        .map(|s| s.title.as_str())
        .collect();
    assert_eq!(
        titles,
        ["Plan the weekend", "Gym check-in", "Dinner idea", "Inbox"]
    );
    assert_eq!(parsed.stale_at, None);

    let long = format!("- {} | p\n- a | b\n- No prompt", "x".repeat(29));
    assert!(parse(&long, &now).is_err());
    assert!(parse("Sure! Here are some ideas", &now).is_err());
}

fn singapore(time: &str) -> LocalTime {
    LocalTime {
        time: time.parse().expect("valid time"),
        timezone: Some(Tz::Asia__Singapore),
    }
}

#[test]
fn a_refusal_pauses_background_passes_for_an_hour() {
    let refusals = Refusals::new();
    let start = Instant::now();
    assert!(!refusals.paused(start));
    refusals.refuse(start);
    assert!(refusals.paused(start));
    assert!(refusals.paused(start + REFUSED_PAUSE - Duration::from_secs(1)));
    assert!(!refusals.paused(start + REFUSED_PAUSE));
}
