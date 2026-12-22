use super::*;
use crate::{
    account::user::UserKey,
    protocol::{EmailRef, MailApp},
    store::{CreateRun, FinishedTurn, RunStatus, TestDb, test_chat},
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
        tool_with("a", "Recalling memories", r#"{"query":"tea"}"#),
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
                bump: true,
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
    let arguments = store.tool_arguments(chat).await.unwrap();
    assert_eq!(
        arguments,
        [ToolArguments {
            call_id: "a".to_owned(),
            arguments: r#"{"query":"tea"}"#.to_owned(),
        }]
    );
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
        email: None,
    };
    let email = EmailRef {
        app: MailApp::Fastmail,
        id: "e1".to_owned(),
        account: Some("work".to_owned()),
    };
    let fields = vec![
        field("Folder", "Receipts", None),
        ApprovalField {
            email: Some(email),
            ..field("Subject", "Your order", Some(1))
        },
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
                    arguments: r#"{"ids":["m1","m2"],"token":"••••••"}"#.to_owned(),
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
                bump: true,
                carried: TurnRecord::default(),
                thoughts: &[],
            }),
            RunStatus::Completed,
        )
        .await
        .unwrap();

    let stored: Vec<(Vec<ApprovalField>, String)> = store
        .chat_messages(chat)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|message| match message.body {
            StoredBody::Approval { approval, .. } => Some((approval.fields, approval.arguments)),
            _ => None,
        })
        .collect();
    assert_eq!(
        stored,
        [(fields, r#"{"ids":["m1","m2"],"token":"••••••"}"#.to_owned())]
    );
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
                bump: true,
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
                bump: true,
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

#[tokio::test]
async fn a_turn_with_nul_bytes_is_saved_whole() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let chat = test_chat("s1");
    let CreateRun::Created(run) = store
        .create_prompt_run(&alice, chat, "req-1", "cat the\0file")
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
                context: &context,
                prompt_tokens: Some(0),
                steps: &steps,
                stands_alone: false,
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
async fn actions_with_nul_bytes_are_kept() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    store
        .record_actions(&alice, &["Mac: ran cat\0".to_owned()])
        .await
        .unwrap();

    let actions = store.recent_actions(&alice, 5).await.unwrap();
    assert_eq!(actions[0].description, "Mac: ran cat\u{FFFD}");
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
