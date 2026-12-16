use super::*;
use serde_json::json;

#[test]
fn a_connected_apps_tool_names_its_app() {
    assert_eq!(
        app_of("GOOGLECALENDAR_EVENTS_LIST").as_deref(),
        Some("googlecalendar")
    );
    assert_eq!(app_of("GMAIL_FETCH_EMAILS").as_deref(), Some("gmail"));
    assert_eq!(app_of("show_cards"), None);
    assert_eq!(app_of("web_search"), None);
    assert_eq!(app_of("desktop"), None);
}

#[test]
fn calendar_events_become_rows_with_their_times_and_guests() {
    let output = json!({
        "successful": true,
        "data": { "items": [
            {
                "summary": "Design Review",
                "start": { "dateTime": "2026-12-09T15:00:00-05:00" },
                "end": { "dateTime": "2026-12-09T16:00:00-05:00" },
                "htmlLink": "https://www.google.com/calendar/event?eid=abc",
                "location": "Room 4",
                "attendees": [
                    { "email": "me@example.com", "self": true },
                    { "email": "maya@example.com" },
                    { "email": "marcus@example.com", "displayName": "Marcus" },
                ],
            },
            { "summary": "Holiday", "start": { "date": "2026-12-10" } },
            { "summary": "No time at all" },
        ] },
    })
    .to_string();
    let rows = of("GOOGLECALENDAR_EVENTS_LIST", &output);
    assert_eq!(rows.len(), 2);
    let review = &rows[0];
    assert_eq!(review.kind, RowKind::Event);
    assert_eq!(review.title, "Design Review");
    assert_eq!(review.start.as_deref(), Some("2026-12-09T15:00:00-05:00"));
    assert_eq!(review.end.as_deref(), Some("2026-12-09T16:00:00-05:00"));
    assert_eq!(review.subtitle.as_deref(), Some("Room 4"));
    assert_eq!(review.app.as_deref(), Some("googlecalendar"));
    assert_eq!(review.people, ["maya@example.com", "Marcus"]);
    assert!(review.url.is_some());
    assert_eq!(rows[1].start.as_deref(), Some("2026-12-10"));
}

#[test]
fn emails_become_rows_with_their_sender() {
    let output = json!({ "data": { "messages": [{
        "subject": "Lease renewal",
        "sender": "Sam Lee <sam@example.com>",
        "messageTimestamp": "2026-12-09T09:12:00Z",
        "threadId": "18c2f",
        "preview": { "body": "Can we talk on Friday?" },
    }] } })
    .to_string();
    let rows = of("GMAIL_FETCH_EMAILS", &output);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, RowKind::Mail);
    assert_eq!(rows[0].subtitle.as_deref(), Some("Sam Lee"));
    assert_eq!(
        rows[0].url.as_deref(),
        Some("https://mail.google.com/mail/u/0/#all/18c2f")
    );
    assert_eq!(rows[0].facts, ["Can we talk on Friday?"]);
}

#[test]
fn a_result_carried_as_a_string_of_json_is_read_too() {
    let inner = json!([{ "summary": "Kickball", "start": { "dateTime": "2026-12-09T19:10:00Z" } }]);
    let output = json!({ "content": inner.to_string() }).to_string();
    assert_eq!(of("GOOGLECALENDAR_FIND_EVENT", &output).len(), 1);
}

#[test]
fn shown_cards_and_products_become_rows() {
    let cards = json!({ "cards": [{
        "kind": "event", "title": "Jazz night", "url": "https://example.com/jazz",
        "event": { "start": "2026-12-12T20:00:00+01:00", "venue": "Blue Room" },
    }] })
    .to_string();
    let rows = of("show_cards", &cards);
    assert_eq!(rows[0].kind, RowKind::Event);
    assert_eq!(rows[0].subtitle.as_deref(), Some("Blue Room"));
    assert_eq!(rows[0].start.as_deref(), Some("2026-12-12T20:00:00+01:00"));

    let products = json!({ "products": [{
        "title": "Kettle", "url": "https://shop.example.com/kettle", "store": "Shop", "price": 49.0, "currency": "EUR",
    }] })
    .to_string();
    let rows = of("show_products", &products);
    assert_eq!(rows[0].kind, RowKind::Product);
    assert_eq!(rows[0].subtitle.as_deref(), Some("Shop · €49"));
}

#[test]
fn other_results_give_no_rows() {
    assert!(
        of(
            "web_search",
            r#"{"summary":"x","start":{"date":"2026-01-01"}}"#
        )
        .is_empty()
    );
    assert!(of("GMAIL_SEND_EMAIL", "sent").is_empty());
}

#[test]
fn a_task_checklist_tells_how_far_it_got() {
    let output = json!({ "type": "task_progress", "steps": [
        { "label": "Open GitHub", "status": "completed" },
        { "label": "Read notifications", "status": "completed" },
        { "label": "Sum up", "status": "in_progress" },
    ] })
    .to_string();
    assert_eq!(
        progress_of("task_progress", &output),
        Some(Progress { done: 2, total: 3 })
    );
    assert_eq!(progress_of("task_progress", r#"{"steps":[]}"#), None);
    assert_eq!(progress_of("web_search", &output), None);
}
