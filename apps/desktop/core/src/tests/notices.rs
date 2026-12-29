use super::*;
use thingy_proto::{Approval, PendingApproval};

fn asks(action: &str) -> Notice {
    Notice {
        title: "Allow?".into(),
        body: "Likes tea".into(),
        session_id: Uuid::new_v4().to_string(),
        app: None,
        approval: Some(PendingApproval {
            run_id: "run".into(),
            query_id: "query".into(),
            approval: Approval {
                app: "Memory".into(),
                action: action.into(),
                fields: Vec::new(),
                arguments: String::new(),
            },
        }),
        changed: false,
        group: false,
        waiting: false,
    }
}

#[test]
fn a_notification_allows_no_save_from_a_shared_chat() {
    let save = asks("save a memory from a shared chat");
    assert_eq!(ask(&save), None);
    // A click still opens the chat, where all of the text shows.
    assert!(matches!(
        click_target(&save),
        CenterTarget::Chat { session: Some(_) }
    ));
    assert!(ask(&asks("send email")).is_some());
}
