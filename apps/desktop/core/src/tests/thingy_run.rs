use super::*;

fn user(timestamp: i64, content: &str) -> HistoryEntry {
    HistoryEntry::User {
        content: content.to_owned(),
        timestamp,
        auto: None,
    }
}

fn retried(at: Option<i64>, text: &str) -> Retried {
    Retried {
        at,
        text: text.to_owned(),
        thinking: None,
        model: None,
    }
}

#[test]
fn retry_finds_its_prompt_by_time_not_by_count() {
    // Older prompts the chat has not drawn, and one whose turn was lost,
    // put the desktop's count of prompts off; the time is not.
    let entries = vec![user(1, "first"), user(2, "again"), user(3, "again")];

    assert_eq!(
        retried_at(entries.clone(), &retried(Some(2), "again")),
        Some(2)
    );
    assert_eq!(retried_at(entries, &retried(Some(3), "again")), Some(3));
}

#[test]
fn a_prompt_drawn_as_sent_is_found_by_its_words() {
    // A prompt sent into a running reply has no time here until the chat
    // reloads; the newest with its words is the one.
    let entries = vec![user(1, "go"), user(2, "move it"), user(3, "go")];

    assert_eq!(retried_at(entries.clone(), &retried(None, " go ")), Some(3));
    assert_eq!(retried_at(entries, &retried(Some(99), "move it")), Some(2));
}

#[test]
fn a_prompt_the_server_never_kept_is_not_found() {
    let entries = vec![user(1, "first")];

    assert_eq!(retried_at(entries, &retried(None, "lost")), None);
}

fn reach(event: Option<BarEvent>) -> Option<Reach> {
    match event {
        Some(BarEvent::Connection { reach }) => Some(reach),
        _ => None,
    }
}

#[test]
fn a_lost_server_is_told_once_and_its_return_once() {
    let mut reaching = Reaching::default();

    // Opening on the first try says nothing.
    assert_eq!(reach(reaching.opened()), None);

    // Every failed try but the first is already told.
    assert_eq!(reach(reaching.failed()), Some(Reach::Lost));
    assert_eq!(reach(reaching.failed()), None);

    assert_eq!(reach(reaching.opened()), Some(Reach::Back));
    assert_eq!(reach(reaching.opened()), None);
}

#[test]
fn bar_events_for_progress_read_as_the_bar_expects() {
    let lost = serde_json::to_value(BarEvent::Connection { reach: Reach::Lost }).expect("encodes");
    let compacting = serde_json::to_value(BarEvent::Compacting).expect("encodes");

    assert_eq!(
        lost,
        serde_json::json!({ "kind": "connection", "reach": "lost" })
    );
    assert_eq!(compacting, serde_json::json!({ "kind": "compacting" }));
}
