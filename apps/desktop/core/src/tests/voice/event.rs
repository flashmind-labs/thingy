use super::*;
use serde_json::json;

#[test]
fn the_orb_reads_an_approval_and_its_answer() {
    let waiting = Waiting {
        session: "chat".into(),
        approval: Asking {
            query_id: "q1".into(),
            app: "Fastmail".into(),
            action: "Send email".into(),
            fields: vec![Field {
                label: "To".into(),
                value: "Alex".into(),
                item: None,
                email: None,
            }],
            arguments: r#"{"to":"alex@example.com"}"#.into(),
        },
        work: false,
    };
    let asked = serde_json::to_value(LiveEvent::Approval(waiting)).expect("it serializes");
    assert_eq!(
        asked,
        json!({
            "kind": "approval",
            "session": "chat",
            "approval": {
                "query_id": "q1",
                "app": "Fastmail",
                "action": "Send email",
                "fields": [{ "label": "To", "value": "Alex", "item": null, "email": null }],
                "arguments": r#"{"to":"alex@example.com"}"#,
            },
            "work": false,
        })
    );
    let answered = LiveEvent::Answered {
        session: "chat".into(),
        query_id: "q1".into(),
        run: "r1".into(),
        decision: Decision::Always,
    };
    assert_eq!(
        serde_json::to_value(answered).expect("it serializes"),
        json!({ "kind": "answered", "session": "chat", "query_id": "q1", "run": "r1", "decision": "always" })
    );
}

#[test]
fn a_sent_message_names_its_run_for_the_bar() {
    let sent = LiveEvent::Sent {
        session: "chat".into(),
        text: "hi".into(),
        run: "r1".into(),
    };
    assert_eq!(
        serde_json::to_value(sent).expect("it serializes"),
        json!({ "kind": "sent", "session": "chat", "text": "hi", "run": "r1" })
    );
}

fn notice(title: &str, body: &str) -> Notice {
    Notice {
        title: title.into(),
        body: body.into(),
        session_id: String::new(),
        app: None,
        approval: None,
        changed: false,
        group: false,
        waiting: false,
    }
}

#[test]
fn the_card_shows_the_title_and_the_start_of_the_text() {
    let card = NoticeCard::of(1, &notice(" Inbox sweep ", "Two emails\n\nneed a reply."));
    assert_eq!(card.title, "Inbox sweep");
    assert_eq!(card.snippet, "Two emails need a reply.");
    let long = NoticeCard::of(2, &notice("", &"word ".repeat(100)));
    assert_eq!(long.title, "Thingy");
    assert!(long.snippet.ends_with('…'));
    assert!(long.snippet.chars().count() <= SNIPPET + 1);
}

#[test]
fn the_note_key_reaches_the_bar_as_a_step() {
    let held = LiveEvent::NoteKey {
        step: NoteKey::Finish,
    };

    assert_eq!(
        serde_json::to_value(held).expect("it serializes"),
        json!({ "kind": "note_key", "step": "finish" })
    );
}
