use super::*;

fn madrid() -> Tz {
    "Europe/Madrid".parse().expect("a zone")
}

/// Wednesday 2026-12-16, 10:30 in Madrid.
fn now() -> DateTime<Utc> {
    local_instant(NaiveDate::from_ymd_opt(2026, 12, 16).unwrap(), 10, madrid()).unwrap()
        + Duration::minutes(30)
}

fn local(span: (DateTime<Utc>, DateTime<Utc>)) -> (String, String) {
    let show = |at: DateTime<Utc>| {
        at.with_timezone(&madrid())
            .format("%Y-%m-%d %H:%M")
            .to_string()
    };
    (show(span.0), show(span.1))
}

#[test]
fn a_named_day_is_the_whole_local_day() {
    let span = mentioned_span("what did I do yesterday?", now(), madrid()).unwrap();
    assert_eq!(
        local(span),
        ("2026-12-15 00:00".to_owned(), "2026-12-16 00:00".to_owned())
    );
}

#[test]
fn a_weekday_and_hour_narrow_to_that_hour() {
    let span = mentioned_span("What did I do Tuesday at 3pm", now(), madrid()).unwrap();
    assert_eq!(
        local(span),
        ("2026-12-15 14:00".to_owned(), "2026-12-15 17:00".to_owned())
    );
    let span = mentioned_span("on Monday at 3", now(), madrid()).unwrap();
    assert_eq!(local(span).0, "2026-12-14 14:00");
}

#[test]
fn parts_of_days_and_spanish_words_count() {
    let span = mentioned_span("ayer por la tarde", now(), madrid()).unwrap();
    assert_eq!(
        local(span),
        ("2026-12-15 12:00".to_owned(), "2026-12-15 18:00".to_owned())
    );
    let span = mentioned_span("last night", now(), madrid()).unwrap();
    assert_eq!(local(span).0, "2026-12-15 18:00");
    let span = mentioned_span("last week", now(), madrid()).unwrap();
    assert_eq!(
        local(span),
        ("2026-12-07 00:00".to_owned(), "2026-12-14 00:00".to_owned())
    );
}

#[test]
fn no_day_means_no_span() {
    assert!(mentioned_span("what does Ana do?", now(), madrid()).is_none());
    assert!(mentioned_span("call me at 3pm", now(), madrid()).is_none());
}

#[test]
fn memory_hours_read_in_local_time() {
    let at = local_instant(NaiveDate::from_ymd_opt(2026, 7, 1).unwrap(), 15, madrid()).unwrap();
    assert_eq!(at.to_rfc3339(), "2026-07-01T13:00:00+00:00");
    assert_eq!(local_hour(at, madrid()), "2026-07-01 15:00");
}

#[test]
fn days_are_named_in_many_languages() {
    let yesterday = ("2026-12-15 00:00".to_owned(), "2026-12-16 00:00".to_owned());

    for said in [
        "qu'est-ce que j'ai fait hier ?",
        "was habe ich gestern gemacht?",
        "cosa ho fatto ieri?",
        "o que eu fiz ontem?",
        "wat deed ik gisteren?",
        "què vaig fer ahir?",
        "ce que j'ai fait il y a 1 jour",
        "vor 1 Tag",
    ] {
        let span = mentioned_span(said, now(), madrid()).unwrap_or_else(|| panic!("{said}"));
        assert_eq!(local(span), yesterday, "{said}");
    }

    let monday = mentioned_span("was war am Montag um 15 Uhr", now(), madrid()).unwrap();
    assert_eq!(
        local(monday),
        ("2026-12-14 14:00".to_owned(), "2026-12-14 17:00".to_owned())
    );
    let evening = mentioned_span("hier soir", now(), madrid()).unwrap();
    assert_eq!(
        local(evening),
        ("2026-12-15 18:00".to_owned(), "2026-12-16 00:00".to_owned())
    );
    let before = mentioned_span("avant-hier", now(), madrid()).unwrap();
    assert_eq!(local(before).0, "2026-12-14 00:00");
    let week = mentioned_span("la semaine dernière", now(), madrid()).unwrap();
    assert_eq!(local(week).0, "2026-12-07 00:00");
}

#[test]
fn german_hier_means_here() {
    assert!(mentioned_span("ich bin hier", now(), madrid()).is_none());
}

#[test]
fn a_question_about_the_past_is_told_apart_from_a_request() {
    for asked in [
        "what did we do today?",
        "¿Qué hicimos ayer?",
        "remind me what happened on Tuesday",
        "was haben wir gestern gemacht",
    ] {
        assert!(asks_about_past(asked), "{asked}");
    }

    for request in ["summarize msgs from today", "plan my day tomorrow"] {
        assert!(!asks_about_past(request), "{request}");
    }
}
