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
