use super::*;
use crate::{
    account::user::UserKey,
    protocol::ChatPick,
    store::{CreateRun, FinishedTurn, NewRun, RunStatus, TestDb, test_chat},
};
use flashmind::core::{Conversation, ConversationEntry};

fn tool(call_id: &str, description: &str) -> Step {
    tool_with(call_id, description, "")
}

fn tool_with(call_id: &str, description: &str, arguments: &str) -> Step {
    Step {
        sent_at: Utc::now(),
        body: StepBody::Tool {
            call_id: call_id.to_owned(),
            name: "recall".to_owned(),
            output: "tea".to_owned(),
            success: true,
            description: description.to_owned(),
            arguments: arguments.to_owned(),
        },
    }
}

#[tokio::test]
async fn a_turn_with_nul_bytes_is_saved_whole() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let chat = test_chat("s1");
    let CreateRun::Created(run) = store
        .create_prompt_run_for_bot(
            &alice,
            NewRun {
                id: Uuid::new_v4(),
                chat,
                request: "req-1",
                message: "cat the\0file",
                bot_id: None,
            },
            &ChatPick::default(),
        )
        .await
        .unwrap()
    else {
        panic!("the run was not created");
    };
    let steps = [
        Step {
            sent_at: Utc::now(),
            body: StepBody::User {
                content: "cat the\0file".to_owned(),
                turn: TurnRecord {
                    reasoning: "think\0ing".to_owned(),
                    ..TurnRecord::default()
                },
            },
        },
        Step {
            sent_at: Utc::now(),
            body: StepBody::Tool {
                call_id: "a\0".to_owned(),
                name: "server_run_command".to_owned(),
                output: "ELF\0\0\0binary".to_owned(),
                success: true,
                description: "Running cat\0".to_owned(),
                arguments: "{\"command\":\"cat\0\"}".to_owned(),
            },
        },
        Step {
            sent_at: Utc::now(),
            body: StepBody::Approval {
                query_id: "q".to_owned(),
                approval: Approval {
                    app: "Mac\0".to_owned(),
                    action: "run\0".to_owned(),
                    fields: vec![ApprovalField {
                        label: "Command\0".to_owned(),
                        value: "cat\0".to_owned(),
                        item: None,
                        email: None,
                    }],
                    arguments: "{\"command\":\"cat\0\"}".to_owned(),
                },
            },
        },
        Step {
            sent_at: Utc::now(),
            body: StepBody::Assistant {
                content: "It holds\0 bytes".to_owned(),
            },
        },
    ];
    let thoughts = [StepThought {
        at: 1,
        text: "a\0thought".to_owned(),
    }];
    let mut context = Conversation::new();
    context.add(ConversationEntry::user("cat the\0file"));
    store
        .finish(
            &alice,
            &run,
            Some(FinishedTurn {
                memories: &[],
                context: &context,
                prompt_tokens: Some(0),
                steps: &steps,
                bump: true,
                carried: TurnRecord::default(),
                thoughts: &thoughts,
            }),
            RunStatus::Cancelled,
        )
        .await
        .unwrap();

    let messages = store.chat_messages(chat).await.unwrap();
    let texts: Vec<String> = messages
        .iter()
        .map(|message| match &message.body {
            StoredBody::User { content, turn } => {
                format!("{content}|{}|{}", turn.reasoning, turn.thoughts[0].text)
            }
            StoredBody::Tool {
                call_id,
                output,
                description,
                ..
            } => format!("{call_id}|{output}|{description}"),
            StoredBody::Approval { approval, .. } => format!(
                "{}|{}|{}|{}",
                approval.app, approval.action, approval.fields[0].label, approval.fields[0].value
            ),
            StoredBody::Assistant { content } => content.clone(),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(
        texts,
        [
            "cat the\u{FFFD}file|think\u{FFFD}ing|a\u{FFFD}thought",
            "a\u{FFFD}|ELF\u{FFFD}\u{FFFD}\u{FFFD}binary|Running cat\u{FFFD}",
            "Mac\u{FFFD}|run\u{FFFD}|Command\u{FFFD}|cat\u{FFFD}",
            "It holds\u{FFFD} bytes",
        ]
    );
}

#[tokio::test]
async fn a_step_postgres_refuses_is_saved_bare_with_the_rest() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    // Any refusal of one row will do: this one stands in for a bad byte.
    sqlx::query("ALTER TABLE tool_calls ADD CONSTRAINT no_boom CHECK (output <> 'boom')")
        .execute(&store.pool)
        .await
        .unwrap();
    let alice = UserKey::for_test("alice");
    let chat = test_chat("s1");
    let CreateRun::Created(run) = store
        .create_run(&alice, chat, "req-1", "Look")
        .await
        .unwrap()
    else {
        panic!("the run was not created");
    };
    let mut boom = tool("b", "Reading");
    if let StepBody::Tool { output, .. } = &mut boom.body {
        *output = "boom".to_owned();
    }
    let steps = [
        Step {
            sent_at: Utc::now(),
            body: StepBody::User {
                content: "Look".to_owned(),
                turn: TurnRecord::default(),
            },
        },
        tool("a", "Recalling memories"),
        boom,
        tool("c", "Recalling memories"),
        Step {
            sent_at: Utc::now(),
            body: StepBody::Assistant {
                content: "Done".to_owned(),
            },
        },
    ];
    let context = Conversation::new();
    store
        .finish(
            &alice,
            &run,
            Some(FinishedTurn {
                memories: &[],
                context: &context,
                prompt_tokens: Some(0),
                steps: &steps,
                bump: true,
                carried: TurnRecord::default(),
                thoughts: &[],
            }),
            RunStatus::Completed,
        )
        .await
        .unwrap();

    let kept: Vec<String> = store
        .chat_messages(chat)
        .await
        .unwrap()
        .into_iter()
        .map(|message| match message.body {
            StoredBody::User { content, .. } | StoredBody::Assistant { content } => content,
            StoredBody::Tool {
                call_id, output, ..
            } => format!("{call_id}:{output}"),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(
        kept,
        [
            "Look",
            "a:tea",
            "b:(The output could not be saved.)",
            "c:tea",
            "Done"
        ]
    );
}
