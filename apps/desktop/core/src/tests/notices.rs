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
                arguments: String::new(),
            },
        }),
        changed: false,
        group,
        waiting: false,
    }
}

#[test]
fn a_click_opens_the_chat() {
    let id = Uuid::new_v4();
    assert_eq!(
        click_target(&sample(&id.to_string(), None, false)),
        CenterTarget::Chat { session: Some(id) }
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
    assert_eq!(ask(&sample("g1", Some(""), true)), None);
    let mut resolved = sample(&id, Some(""), false);
    resolved.changed = true;
    assert_eq!(ask(&resolved), None);
}

#[test]
fn waiting_input_notices_skip_alert_lookup_and_open_the_chat() {
    let id = Uuid::new_v4();
    let mut plain = sample(&id.to_string(), None, false);
    assert!(may_be_alert(&plain));

    plain.waiting = true;
    assert!(!may_be_alert(&plain));
    assert_eq!(ask(&plain), None);
    assert_eq!(
        click_target(&plain),
        CenterTarget::Chat { session: Some(id) }
    );
    assert!(!may_be_alert(&sample(&id.to_string(), Some("run1"), false)));
}

#[test]
fn waiting_reason_classifies_chat_prompts_and_skips_other_notices() {
    let id = Uuid::new_v4().to_string();

    assert_eq!(
        waiting_reason(&sample(&id, Some("run1"), false)),
        Some(WaitingReason::Approval)
    );
    assert_eq!(
        waiting_reason(&sample(&id, Some(""), false)),
        Some(WaitingReason::Approval)
    );

    let mut choice = sample(&id, None, false);
    choice.title = "Input needed".into();
    choice.waiting = true;
    assert_eq!(waiting_reason(&choice), Some(WaitingReason::Input));

    let mut secret = sample(&id, None, false);
    secret.title = "Secret needed".into();
    secret.waiting = true;
    assert_eq!(waiting_reason(&secret), Some(WaitingReason::Secret));

    let alert = sample(&id, None, false);
    assert_eq!(waiting_reason(&alert), None);

    let mut resolved = sample(&id, Some(""), false);
    resolved.changed = true;
    assert_eq!(waiting_reason(&resolved), None);

    let mut empty = choice.clone();
    empty.session_id.clear();
    assert_eq!(waiting_reason(&empty), None);

    let mut group = choice;
    group.group = true;
    assert_eq!(waiting_reason(&group), None);
}
