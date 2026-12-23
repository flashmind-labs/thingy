use super::*;

#[test]
fn parses_gmail_page() {
    let data = json!({
        "messages": [
            {
                "messageId": "m1",
                "messageTimestamp": "2026-03-01T10:00:00Z",
                "sender": "Sam <sam@example.com>",
                "to": "me@example.com",
                "subject": "Dinner",
                "messageText": "See you Friday",
                "labelIds": ["INBOX"]
            },
            {
                "messageId": "m2",
                "messageTimestamp": "2026-02-01T10:00:00Z",
                "subject": "Re: trip",
                "messageText": "Booked",
                "labelIds": ["SENT"]
            },
            {"messageId": "m3"}
        ],
        "nextPageToken": "next"
    });
    let page = parse_gmail(&data).unwrap();
    assert_eq!(page.emails.len(), 2);
    assert!(!page.emails[0].sent && page.emails[1].sent);
    assert_eq!(page.emails[0].body, "See you Friday");
    assert_eq!(page.next.as_deref(), Some("next"));
}

#[test]
fn parses_outlook_page() {
    let data = json!({
        "value": [
            {
                "id": "o1",
                "receivedDateTime": "2026-03-01T10:00:00Z",
                "from": {"emailAddress": {"name": "Sam", "address": "sam@example.com"}},
                "toRecipients": [
                    {"emailAddress": {"name": "me@example.com", "address": "me@example.com"}},
                    {"emailAddress": {"name": "Alex", "address": "alex@example.com"}}
                ],
                "subject": "Dinner",
                "body": {"contentType": "html", "content": "<html><body><p>See you <b>Friday</b></p></body></html>"},
                "parentFolderId": "inbox-id",
                "isDraft": false
            },
            {
                "id": "o2",
                "receivedDateTime": "2026-03-02T10:00:00Z",
                "subject": "Re: trip",
                "body": {"contentType": "text", "content": "Booked"},
                "parentFolderId": "sent-id"
            },
            {"id": "o3", "receivedDateTime": "2026-03-03T10:00:00Z", "isDraft": true},
            {"id": "o4"}
        ],
        "next_page_token": "next"
    });
    let page = parse_outlook(&data, Some("sent-id")).unwrap();
    assert_eq!(page.emails.len(), 2);
    let (first, second) = (&page.emails[0], &page.emails[1]);
    assert_eq!(first.from, "Sam <sam@example.com>");
    assert_eq!(first.to, "me@example.com, Alex <alex@example.com>");
    assert_eq!(first.body.trim(), "See you Friday");
    assert!(!first.sent && second.sent);
    assert_eq!(second.body, "Booked");
    assert_eq!(page.next.as_deref(), Some("next"));
}

#[test]
fn bulk_mail_is_from_a_marketing_sender_with_a_way_to_leave() {
    let email = |from: &str, body: &str| Email {
        id: "m".into(),
        received: Utc::now(),
        from: from.into(),
        to: String::new(),
        subject: String::new(),
        sent: false,
        bulk: false,
        thread: None,
        body: body.into(),
    };
    let footer = "This week's offers.\nUnsubscribe here";
    assert!(is_bulk(&email("Shop <weekly-offers@shop.example>", footer)));
    assert!(is_bulk(&email(
        "news@paper.example",
        "Para darse de baja, pulse aquí"
    )));
    assert!(is_bulk(&email(
        "Shop <hello.newsletter@shop.example>",
        footer
    )));

    // A person, and an alert from a no-reply sender, still reach triage.
    assert!(!is_bulk(&email("Ana <ana@example.com>", footer)));
    let alert = "Your flight was moved.
Unsubscribe from alerts";
    assert!(!is_bulk(&email(
        "Airline <no-reply@airline.example>",
        alert
    )));
    assert!(!is_bulk(&email("Newson <j.newson@example.com>", footer)));
}
