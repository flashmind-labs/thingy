use super::*;
use crate::approvals::Asking;

fn waiting(session: &str, query_id: &str, work: bool) -> Waiting {
    Waiting {
        session: session.into(),
        approval: Asking {
            query_id: query_id.into(),
            app: "Slack".into(),
            action: "Send message".into(),
            fields: Vec::new(),
            arguments: String::new(),
        },
        work,
    }
}

fn notice(session: &str) -> Notice {
    Notice {
        title: "Allow Slack: Send message?".into(),
        body: String::new(),
        session_id: session.into(),
        app: None,
        approval: None,
        changed: false,
        group: false,
        waiting: false,
    }
}

#[test]
fn an_answered_approval_is_not_notified_when_live_mode_ends() {
    let mut asks = Asks::default();
    asks.add(waiting("a", "q1", true), Some(notice("a")));
    asks.add(waiting("b", "q2", false), Some(notice("b")));
    assert!(asks.remove("q1").is_some());
    assert!(asks.remove("q1").is_none());
    let left = asks.into_notices();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].session_id, "b");
}
