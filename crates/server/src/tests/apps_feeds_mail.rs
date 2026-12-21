use super::*;

#[test]
fn parses_fastmail_page() {
    let data = json!({
        "results": [
            {
                "id": "m1",
                "receivedAt": "2026-03-01T10:00:00Z",
                "from": [{"name": "Sam", "email": "sam@example.com"}],
                "to": [{"email": "me@example.com"}],
                "subject": "Dinner",
                "preview": "See you Friday",
                "folder": {"role": "inbox"}
            },
            {
                "id": "m2",
                "receivedAt": "2026-02-01T10:00:00Z",
                "subject": "Re: trip",
                "preview": "Booked",
                "folder": {"role": "sent"}
            },
            {"id": "m3"}
        ],
        "hasMore": true,
        "nextCursor": "next"
    });
    let page = parse_fastmail(&data).unwrap();
    assert_eq!(page.emails.len(), 2);
    assert!(!page.emails[0].sent && page.emails[1].sent);
    assert_eq!(page.emails[0].from, "Sam <sam@example.com>");
    assert_eq!(page.emails[0].body, "See you Friday");
    assert_eq!(page.next.as_deref(), Some("next"));
}

#[test]
fn memory_evidence_searches_mail_without_unread_filter() {
    assert_eq!(
        Listing::Evidence("Example topic").query_term(),
        "\"Example topic\" "
    );
    assert_eq!(Listing::Unread.query_term(), "is:unread ");
    assert_eq!(Listing::All.query_term(), "");
}
