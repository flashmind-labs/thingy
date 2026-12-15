use super::*;
use crate::{
    account::user::UserKey,
    store::{CreateRun, FinishedTurn, RunStatus, TestDb, test_chat},
};
use flashmind::core::{Conversation, ConversationEntry};

fn tool(call_id: &str, description: &str) -> Step {
    Step {
        sent_at: Utc::now(),
        body: StepBody::Tool {
            call_id: call_id.to_owned(),
            name: "recall".to_owned(),
            output: "tea".to_owned(),
            success: true,
            description: description.to_owned(),
        },
    }
}

#[tokio::test]
async fn tool_steps_keep_what_they_showed() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let chat = test_chat("s1");
    let CreateRun::Created(run) = store
        .create_run(&alice, chat, "req-1", "What do I like?")
        .await
        .unwrap()
    else {
        panic!("the run was not created");
    };
    let steps = [
        Step {
            sent_at: Utc::now(),
            body: StepBody::User {
                content: "What do I like?".to_owned(),
                turn: TurnRecord::default(),
            },
        },
        tool("a", "Recalling memories"),
        // Saved without one, as every step was before descriptions.
        tool("b", ""),
    ];
    let mut context = Conversation::new();
    context.add(ConversationEntry::user("What do I like?"));
    store
        .finish(
            &alice,
            &run,
            Some(FinishedTurn {
                context: &context,
                prompt_tokens: Some(0),
                steps: &steps,
                stands_alone: false,
                carried: TurnRecord::default(),
                thoughts: &[],
            }),
            RunStatus::Completed,
        )
        .await
        .unwrap();

    let labels = store.tool_labels(chat).await.unwrap();
    assert_eq!(
        labels,
        [ToolLabel {
            call_id: "a".to_owned(),
            description: "Recalling memories".to_owned(),
        }]
    );
    let described: Vec<String> = store
        .chat_messages(chat)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|message| match message.body {
            StoredBody::Tool { description, .. } => Some(description),
            _ => None,
        })
        .collect();
    assert_eq!(described, ["Recalling memories", ""]);
}

#[tokio::test]
async fn approval_steps_keep_which_item_each_field_describes() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let chat = test_chat("s1");
    let CreateRun::Created(run) = store
        .create_run(&alice, chat, "req-1", "File these")
        .await
        .unwrap()
    else {
        panic!("the run was not created");
    };
    let field = |label: &str, value: &str, item: Option<u32>| ApprovalField {
        label: label.to_owned(),
        value: value.to_owned(),
        item,
    };
    let fields = vec![
        field("Folder", "Receipts", None),
        field("Subject", "Your order", Some(1)),
        field("From", "shop@example.com", Some(1)),
        field("Subject", "Trip booked", Some(2)),
        field("And", "3 more", None),
    ];
    let steps = [
        Step {
            sent_at: Utc::now(),
            body: StepBody::User {
                content: "File these".to_owned(),
                turn: TurnRecord::default(),
            },
        },
        Step {
            sent_at: Utc::now(),
            body: StepBody::Approval {
                query_id: "q1".to_owned(),
                approval: Approval {
                    app: "Fastmail".to_owned(),
                    action: "update email".to_owned(),
                    fields: fields.clone(),
                },
            },
        },
    ];
    let mut context = Conversation::new();
    context.add(ConversationEntry::user("File these"));
    store
        .finish(
            &alice,
            &run,
            Some(FinishedTurn {
                context: &context,
                prompt_tokens: Some(0),
                steps: &steps,
                stands_alone: false,
                carried: TurnRecord::default(),
                thoughts: &[],
            }),
            RunStatus::Completed,
        )
        .await
        .unwrap();

    let stored: Vec<Vec<ApprovalField>> = store
        .chat_messages(chat)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|message| match message.body {
            StoredBody::Approval { approval, .. } => Some(approval.fields),
            _ => None,
        })
        .collect();
    assert_eq!(stored, [fields]);
}

#[tokio::test]
async fn thoughts_sit_before_their_steps_and_resume_with_the_turn() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let chat = test_chat("s1");
    let mut context = Conversation::new();
    context.add(ConversationEntry::user("Tidy my inbox"));
    let CreateRun::Created(run) = store
        .create_run(&alice, chat, "req-1", "Tidy my inbox")
        .await
        .unwrap()
    else {
        panic!("the run was not created");
    };
    let steps = [
        Step {
            sent_at: Utc::now(),
            body: StepBody::User {
                content: "Tidy my inbox".to_owned(),
                turn: TurnRecord::default(),
            },
        },
        tool("a", ""),
    ];
    let thoughts = [
        StepThought {
            at: 1,
            text: "First look.".to_owned(),
        },
        StepThought {
            at: 2,
            text: "Ask first.".to_owned(),
        },
    ];
    store
        .finish(
            &alice,
            &run,
            Some(FinishedTurn {
                context: &context,
                prompt_tokens: Some(0),
                steps: &steps,
                stands_alone: false,
                carried: TurnRecord::default(),
                thoughts: &thoughts,
            }),
            RunStatus::Waiting,
        )
        .await
        .unwrap();

    let CreateRun::Created(resumed) = store.create_run(&alice, chat, "req-2", "").await.unwrap()
    else {
        panic!("the resumed run was not created");
    };
    let more = [tool("b", "")];
    let after = [StepThought {
        at: 1,
        text: "All done.".to_owned(),
    }];
    store
        .finish(
            &alice,
            &resumed,
            Some(FinishedTurn {
                context: &context,
                prompt_tokens: Some(0),
                steps: &more,
                stands_alone: false,
                carried: TurnRecord::default(),
                thoughts: &after,
            }),
            RunStatus::Completed,
        )
        .await
        .unwrap();

    let messages = store.chat_messages(chat).await.unwrap();
    let [opener, a, b] = messages.as_slice() else {
        panic!("unexpected messages: {messages:?}");
    };
    let StoredBody::User { turn, .. } = &opener.body else {
        panic!("the turn has no opener");
    };
    let placed: Vec<(i64, &str)> = turn
        .thoughts
        .iter()
        .map(|thought| (thought.before, thought.text.as_str()))
        .collect();
    assert_eq!(
        placed,
        [
            (a.id, "First look."),
            (b.id, "Ask first."),
            (0, "All done.")
        ]
    );
    let MessageBody::User { turn: wire, .. } = opener.to_wire("alice").body else {
        panic!("the opener is not a user message");
    };
    assert_eq!(wire.thoughts, turn.thoughts);
}
