use super::*;
use thingy_proto::{Approval, PendingApproval};

fn sample(session: &str, run: Option<&str>, group: bool) -> Notice {
    Notice {
        title: "Allow Fastmail: send email?".into(),
        body: "To Sam".into(),
        session_id: session.into(),
        app: None,
        approval: run.map(|run| PendingApproval {
            run_id: run.into(),
            query_id: "q1".into(),
            approval: Approval {
                app: "Fastmail".into(),
                action: "send email".into(),
                fields: Vec::new(),
            },
        }),
        changed: false,
        group,
    }
}

#[test]
fn a_click_opens_the_chat_or_group() {
    let id = Uuid::new_v4();
    assert_eq!(
        click_target(&sample(&id.to_string(), None, false)),
        CenterTarget::Chat { session: Some(id) }
    );
    assert_eq!(
        click_target(&sample("g1", None, true)),
        CenterTarget::Group { id: "g1".into() }
    );
    let mut lost = sample("", None, false);
    lost.app = Some("gmail".into());
    assert_eq!(click_target(&lost), CenterTarget::Apps);
    assert_eq!(
        click_target(&sample("", None, false)),
        CenterTarget::Chat { session: None }
    );
}

#[test]
fn an_alert_opens_in_the_notifications_pane() {
    let id = Uuid::new_v4();
    let target = CenterTarget::Notice { session: Some(id) };
    assert_eq!(
        serde_json::to_value(&target).expect("serializes"),
        serde_json::json!({ "notice": { "session": id } })
    );
}

#[test]
fn approvals_ask_whoever_waits_on_them() {
    let id = Uuid::new_v4().to_string();
    assert_eq!(ask(&sample(&id, None, false)), None);
    assert_eq!(
        ask(&sample(&id, Some("run1"), false)),
        Some(Ask::Turn {
            session: id.clone(),
            query_id: "q1".into()
        })
    );
    assert_eq!(
        ask(&sample(&id, Some(""), false)),
        Some(Ask::Work {
            session: id.clone(),
            query_id: "q1".into()
        })
    );
    assert_eq!(
        ask(&sample("g1", Some(""), true)),
        Some(Ask::Group {
            group: "g1".into(),
            query_id: "q1".into()
        })
    );
    let mut resolved = sample(&id, Some(""), false);
    resolved.changed = true;
    assert_eq!(ask(&resolved), None);
}
