use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::json;

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

#[test]
fn a_gmail_message_shows_its_html_part_and_headers() {
    let data = json!({
        "messageId": "m1",
        "messageTimestamp": "2026-12-01T09:30:00Z",
        "messageText": "fallback",
        "subject": "Short subject",
        "sender": "x@example.com",
        "attachmentList": [{"filename": "invoice.pdf", "mimeType": "application/pdf"}],
        "payload": {
            "mimeType": "multipart/mixed",
            "headers": [
                {"name": "Subject", "value": "December update"},
                {"name": "From", "value": "Jo <jo@example.com>"},
                {"name": "To", "value": "me@example.com"},
                {"name": "Cc", "value": "ann@example.com"},
            ],
            "parts": [{
                "mimeType": "multipart/alternative",
                "parts": [
                    {"mimeType": "text/plain", "body": {"data": b64(b"Hello")}},
                    {"mimeType": "text/html", "body": {"data": b64(b"<p>Hello</p>")}},
                ],
            }],
        },
    });
    let email = gmail_email(&data);
    assert_eq!(email.subject, "December update");
    assert_eq!(email.from, "Jo <jo@example.com>");
    assert_eq!(email.to, "me@example.com");
    assert_eq!(email.cc, "ann@example.com");
    assert_eq!(email.date.as_deref(), Some("2026-12-01T09:30:00Z"));
    assert_eq!(
        email.body,
        EmailBody::Html {
            html: "<p>Hello</p>".to_owned()
        }
    );
    assert_eq!(email.attachments.len(), 1);
    assert_eq!(email.attachments[0].name, "invoice.pdf");
}

#[test]
fn a_gmail_part_is_read_in_its_charset() {
    let data = json!({"payload": {
        "mimeType": "text/plain",
        "headers": [{"name": "Content-Type", "value": "text/plain; charset=\"ISO-8859-1\""}],
        "body": {"data": b64(b"caf\xe9")},
    }});
    assert_eq!(
        gmail_email(&data).body,
        EmailBody::Text {
            text: "café".to_owned()
        }
    );
}

#[test]
fn a_gmail_message_with_no_parts_falls_back_to_its_text() {
    let data = json!({
        "messageText": " Hi there ",
        "payload": {"mimeType": "text/html", "filename": "page.html", "body": {"attachmentId": "a", "size": 9}},
    });
    let email = gmail_email(&data);
    assert_eq!(
        email.body,
        EmailBody::Text {
            text: "Hi there".to_owned()
        }
    );
    // A named part is a file, never the body.
    assert_eq!(email.attachments[0].name, "page.html");
    assert_eq!(email.attachments[0].size, Some(9));
    assert_eq!(email.attachments[0].id.as_deref(), Some("a"));
}

#[test]
fn an_outlook_message_keeps_its_html_and_recipients() {
    let message = json!({
        "subject": "Admin update",
        "from": {"emailAddress": {"name": "Slack", "address": "no-reply@example.com"}},
        "toRecipients": [{"emailAddress": {"address": "me@example.com"}}],
        "receivedDateTime": "2026-12-02T10:00:00Z",
        "body": {"contentType": "html", "content": "<b>Hi</b>"},
    });
    let email = outlook_email(&message);
    assert_eq!(email.from, "Slack <no-reply@example.com>");
    assert_eq!(email.to, "me@example.com");
    assert_eq!(
        email.body,
        EmailBody::Html {
            html: "<b>Hi</b>".to_owned()
        }
    );
    let files = outlook_files(&json!({"value": [
        {"name": "logo.png", "contentType": "image/png", "isInline": true},
        {"id": "AAMk=", "name": "report.xlsx", "size": 2048},
    ]}));
    assert_eq!(files.len(), 1);
    assert_eq!(
        (files[0].name.as_str(), files[0].size),
        ("report.xlsx", Some(2048))
    );
    assert_eq!(files[0].id.as_deref(), Some("AAMk="));
}

#[test]
fn a_fastmail_email_is_text() {
    let found = json!({
        "subject": "Lunch",
        "from": [{"name": "Ann", "email": "ann@example.com"}],
        "to": [{"email": "me@example.com"}],
        "receivedAt": "2026-12-03T12:00:00Z",
        "bodyText": "See you at noon https://example.com/map",
        "attachments": [{"blobId": "b", "name": "menu.pdf", "type": "application/pdf", "size": 10}],
    });
    let email = fastmail_email(&found);
    assert_eq!(email.from, "Ann <ann@example.com>");
    assert_eq!(
        email.body,
        EmailBody::Text {
            text: "See you at noon https://example.com/map".to_owned()
        }
    );
    assert_eq!(
        email.attachments[0].mime.as_deref(),
        Some("application/pdf")
    );
    assert_eq!(email.attachments[0].id.as_deref(), Some("b"));
}

#[test]
fn a_gmail_file_goes_by_its_attachment_id_or_its_part() {
    let data = json!({
        "attachmentList": [{"filename": "invoice.pdf", "mimeType": "application/pdf"}],
        "payload": {"mimeType": "multipart/mixed", "parts": [
            {"partId": "0", "mimeType": "text/plain", "body": {"data": b64(b"Hi")}},
            {"partId": "1", "filename": "invoice.pdf", "body": {"attachmentId": "ANGj", "size": 4}},
        ]},
    });
    // The list left the ID out, so it comes from the part.
    assert_eq!(
        gmail_email(&data).attachments[0].id.as_deref(),
        Some("ANGj")
    );

    let data = json!({"payload": {"mimeType": "multipart/mixed", "parts": [
        {"partId": "0", "mimeType": "text/plain", "body": {"data": b64(b"Hi")}},
        {"partId": "1", "filename": "note.txt", "body": {"data": b64(b"tiny"), "size": 4}},
    ]}});
    let email = gmail_email(&data);
    assert_eq!(email.attachments.len(), 1);
    assert_eq!(email.attachments[0].id.as_deref(), Some("part:1"));
}

#[test]
fn a_long_body_is_cut_on_a_character() {
    let text = "é".repeat(MAX_BODY_BYTES);
    let EmailBody::Text { text } = capped(EmailBody::Text { text }) else {
        panic!("text stays text");
    };
    assert!(text.len() <= MAX_BODY_BYTES);
    assert!(text.chars().all(|c| c == 'é'));
}

#[test]
fn an_empty_html_part_falls_back_to_the_text_part() {
    let data = json!({
        "messageText": "fallback",
        "payload": {"mimeType": "multipart/alternative", "parts": [
            {"mimeType": "text/plain", "body": {"data": "SGkgdGhlcmU"}},
            {"mimeType": "text/html", "body": {"data": ""}},
        ]},
    });
    assert_eq!(
        gmail_email(&data).body,
        EmailBody::Text {
            text: "Hi there".to_owned()
        }
    );
}
