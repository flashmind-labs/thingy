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

#[test]
fn a_click_survives_the_trip_through_a_notification() {
    let session = Uuid::new_v4();
    let click = Click {
        session: session.to_string(),
        target: CenterTarget::Chat {
            session: Some(session),
        },
        ask: Some(Ask::Work {
            session: session.to_string(),
            query_id: "q".into(),
        }),
    };
    let json = serde_json::to_string(&click).expect("a click serializes");

    assert_eq!(serde_json::from_str::<Click>(&json).ok(), Some(click));
}
