use super::*;
use crate::{
    account::user::UserKey,
    protocol::{Approval, MailApp, MessageBody, Update},
    store::{
        CreateRun, FinishedTurn, RunStatus, StoredBody, TestDb,
        messages::{Step, StepBody, TurnRecord},
        test_chat,
    },
};
use chrono::Utc;
use flashmind::{
    core::{Conversation, ConversationEntry},
    types::ToolCall,
};
use serde_json::json;

fn saved(label: &str, value: &str, item: Option<u32>) -> ApprovalField {
    ApprovalField {
        label: label.to_owned(),
        value: value.to_owned(),
        item,
        email: None,
    }
}

#[tokio::test]
async fn a_card_saved_before_emails_opens_them_after_a_start() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let chat = test_chat("s1");
    let CreateRun::Created(run) = store
        .create_run(&alice, chat, "req-1", "Archive these")
        .await
        .unwrap()
    else {
        panic!("the run was not created");
    };
    // What a server before emails saved: the old label and no email on any item.
    let old = vec![
        saved("Destination id", "archive", None),
        saved("Messages", "2", None),
        saved("Subject", "Your receipt", Some(1)),
        saved("From", "shop@example.com", Some(1)),
        saved("Subject", "Weekly digest", Some(2)),
    ];
    let steps = [
        Step {
            sent_at: Utc::now(),
            body: StepBody::User {
                content: "Archive these".to_owned(),
                turn: TurnRecord::default(),
            },
        },
        Step {
            sent_at: Utc::now(),
            body: StepBody::Approval {
                query_id: "move".to_owned(),
                approval: Approval {
                    app: "Outlook".to_owned(),
                    action: "batch move messages".to_owned(),
                    fields: old,
                    arguments: String::new(),
                },
            },
        },
    ];
    let mut context = Conversation::new();
    context.add(ConversationEntry::user("Archive these"));
    context.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "move".into(),
            name: "OUTLOOK_BATCH_MOVE_MESSAGES".into(),
            arguments: json!({"message_ids": ["m1", "m2"], "destination_id": "archive"}),
        }],
        None,
    ));
    store
        .finish(
            &alice,
            &run,
            Some(FinishedTurn {
                context: &context,
                prompt_tokens: Some(0),
                steps: &steps,
                stands_alone: false,
                bump: true,
                carried: TurnRecord::default(),
                thoughts: &[],
            }),
            RunStatus::Completed,
        )
        .await
        .unwrap();
    let before = store.updates_page(&alice, 0).await.unwrap().last;

    super::run(&store.pool).await.unwrap();

    let card = store
        .chat_messages(chat)
        .await
        .unwrap()
        .into_iter()
        .find_map(|message| match message.body {
            StoredBody::Approval { approval, .. } => Some(approval.fields),
            _ => None,
        })
        .unwrap();
    let shown: Vec<(&str, Option<&str>)> = card
        .iter()
        .map(|f| (f.label.as_str(), f.email.as_ref().map(|e| e.id.as_str())))
        .collect();
    assert_eq!(
        shown,
        [
            ("Destination", None),
            ("Messages", None),
            ("Subject", Some("m1")),
            ("From", Some("m1")),
            ("Subject", Some("m2")),
        ]
    );
    assert!(
        card.iter()
            .flat_map(|f| &f.email)
            .all(|e| e.app == MailApp::Outlook)
    );

    // The apps fetch the card again.
    let page = store.updates_page(&alice, before).await.unwrap();
    assert!(page.updates.iter().any(|update| matches!(
        update,
        Update::Message { message, .. }
            if matches!(&message.body, MessageBody::Approval { approval, .. }
                if approval.fields.iter().any(|f| f.email.is_some()))
    )));

    // A second start finds nothing to do.
    let after = store.updates_page(&alice, 0).await.unwrap().last;
    super::run(&store.pool).await.unwrap();
    assert_eq!(store.updates_page(&alice, 0).await.unwrap().last, after);
}
