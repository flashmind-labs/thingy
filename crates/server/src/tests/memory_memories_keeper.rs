use super::*;
use crate::store::TestDb;
use chrono::{TimeZone, Utc};
use flashmind::core::{CancellationToken, ConversationEntry};

fn madrid() -> Tz {
    "Europe/Madrid".parse().expect("a zone")
}

fn keeper_tools(user: &Arc<User>) -> Vec<Arc<dyn Tool>> {
    let view = ChatView::new(&source(&Conversation::new(), at(0), &[]));
    tools(user, "chat", Arc::new(view))
}

fn named<'a>(tools: &'a [Arc<dyn Tool>], name: &str) -> &'a dyn Tool {
    tools
        .iter()
        .find(|tool| tool.name() == name)
        .map(AsRef::as_ref)
        .expect("the tool is offered")
}

fn at(minute: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 15, 13, 0, 0).unwrap() + chrono::Duration::minutes(minute)
}

fn source<'a>(
    conversation: &'a Conversation,
    since: DateTime<Utc>,
    live: &'a [String],
) -> Source<'a> {
    static NO_DESCRIPTIONS: std::sync::LazyLock<HashMap<String, String>> =
        std::sync::LazyLock::new(HashMap::new);
    Source {
        conversation,
        since,
        descriptions: &NO_DESCRIPTIONS,
        live,
        live_at: at(30),
        zone: madrid(),
    }
}

/// `entry` written at minute `minute` of the test hour.
fn at_minute(mut entry: ConversationEntry, minute: i64) -> ConversationEntry {
    entry.timestamp = at(minute);
    entry
}

/// A chat with an earlier turn at minute 0 and a new one from minute 10: the user asks,
/// Thingy sends an email whose result is long, and answers.
fn chat(result: &str) -> Conversation {
    let mut conversation = Conversation::with_system("You are Thingy.");
    conversation.add(at_minute(ConversationEntry::user("My sister is Ana."), 0));
    conversation.add(at_minute(ConversationEntry::assistant("Noted."), 1));
    conversation.add(at_minute(
        ConversationEntry::user("Email her that I will be late"),
        10,
    ));
    conversation.add(at_minute(
        ConversationEntry::assistant_with_tool_calls(
            "",
            vec![ToolCall {
                id: "send".to_owned(),
                name: "GMAIL_SEND_EMAIL".to_owned(),
                arguments: json!({"to": "ana@example.com", "subject": "Running late"}),
            }],
            None,
        ),
        11,
    ));
    conversation.add(at_minute(ConversationEntry::tool("send", result), 11));
    conversation.add(at_minute(ConversationEntry::assistant("Sent."), 12));
    conversation
}

async fn call(tool: &dyn Tool, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call", args, None, &cancel))
        .await
        .expect("the store answers")
}

fn stored_id(result: &ToolResult) -> String {
    let output = result.output();
    output
        .strip_prefix("Stored memory ")
        .and_then(|rest| rest.split(['.', '\n']).next())
        .unwrap_or_else(|| panic!("expected stored memory id in: {output}"))
        .to_owned()
}

#[tokio::test]
async fn remembers_replaces_and_forgets_keeping_history() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store");
    let user = User::for_test(store.clone(), "alice");
    let tools = keeper_tools(&user);
    let (remember, forget) = (named(&tools, REMEMBER), named(&tools, FORGET));

    let stored = call(
        remember,
        json!({"text": "Ana, the user's sister, lives in Porto.", "at": "2026-12-15 18", "kind": "person"}),
    )
    .await;
    assert!(stored.is_success(), "{}", stored.output());
    let id = stored_id(&stored);
    let row = user.memory_rows().await.unwrap().remove(0);
    assert_eq!(row.kind, MemoryKind::Person);
    assert_eq!(
        row.at,
        Utc.with_ymd_and_hms(2026, 12, 15, 17, 0, 0).unwrap()
    );

    let replaced = call(
        remember,
        json!({"text": "Ana, the user's sister, moved to Lisbon.", "at": "2026-12-16 10", "kind": "person", "replaces": id, "reason": "Ana moved"}),
    )
    .await;
    assert!(replaced.is_success(), "{}", replaced.output());
    let rows = user.memory_rows().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].content, "Ana, the user's sister, moved to Lisbon.");
    let history = user.memory_history(&id).await.unwrap();
    assert_eq!(
        history[0].row.content,
        "Ana, the user's sister, lives in Porto."
    );
    assert_eq!(history[0].forgotten, None);
    assert_eq!(history[0].reason.as_deref(), Some("Ana moved"));

    let refused = call(
        remember,
        json!({"text": "x y z", "at": "2026-12-16 10", "kind": "fact", "replaces": "unknown"}),
    )
    .await;
    assert!(!refused.is_success());
    let refused = call(forget, json!({"id": "unknown", "reason": "gone"})).await;
    assert!(!refused.is_success());
    let bad_kind = call(
        remember,
        json!({"text": "x y z", "at": "2026-12-16 10", "kind": "rumour"}),
    )
    .await;
    assert!(!bad_kind.is_success());

    let forgotten = call(forget, json!({"id": id, "reason": "Ana moved back"})).await;
    assert!(forgotten.is_success(), "{}", forgotten.output());
    assert!(user.memory_rows().await.unwrap().is_empty());
    let history = user.memory_history(&id).await.unwrap();
    assert_eq!(history.len(), 2);
    let listed: Vec<crate::protocol::MemoryVersion> = user
        .all_memory_history()
        .await
        .unwrap()
        .into_iter()
        .map(Into::into)
        .collect();
    assert_eq!(listed.len(), 2, "{listed:?}");
    assert!(listed.iter().all(|version| version.memory_id == id));
    assert!(listed.iter().any(|version| version.forgotten
        && version.reason.as_deref() == Some("Ana moved back")
        && version.id == id));
    assert!(listed.iter().any(|version| !version.forgotten
        && version.reason.as_deref() == Some("Ana moved")
        && version.content == "Ana, the user's sister, lives in Porto."
        && version.replaced_at.is_some()
        && version.kind.as_deref() == Some("person")));
    assert!(
        history
            .iter()
            .any(|old| old.forgotten.as_deref() == Some("Ana moved back")
                && old.row.content == "Ana, the user's sister, moved to Lisbon.")
    );

    // Each write the keeper made is kept for Settings, newest first.
    let log = store.agent_log("alice", None).await.unwrap().entries;
    let actions: Vec<_> = log.iter().map(|entry| entry.action).collect();
    assert_eq!(
        actions.last(),
        Some(&crate::protocol::AgentAction::MemoryAdded)
    );
    assert!(actions.contains(&crate::protocol::AgentAction::MemoryUpdated));
    assert!(actions.contains(&crate::protocol::AgentAction::MemoryForgotten));
}

#[tokio::test]
async fn records_stay_after_their_days_and_are_found_by_time() {
    let db = TestDb::new().await.expect("test database");
    let user = User::for_test(db.store().await.expect("store"), "alice");
    let tools = keeper_tools(&user);
    let remember = named(&tools, REMEMBER);

    for (text, at, kind) in [
        (
            "Thingy emailed Ana about the late arrival.",
            "2026-12-15 15",
            "action",
        ),
        ("The user met Ana for dinner.", "2026-12-14 21", "event"),
        (
            "The user prefers tea over coffee.",
            "2026-12-15 09",
            "preference",
        ),
    ] {
        let stored = call(remember, json!({"text": text, "at": at, "kind": kind})).await;
        assert!(stored.is_success(), "{}", stored.output());
    }

    // Done again on another day, it is a second record rather than an update.
    let again = call(
        remember,
        json!({"text": "Thingy emailed Ana about the late arrival.", "at": "2026-12-16 09", "kind": "action"}),
    )
    .await;
    assert!(again.is_success(), "{}", again.output());
    assert_eq!(user.memory_rows().await.unwrap().len(), 4);

    let from = parse_at("2026-12-15 14", madrid()).unwrap();
    let to = parse_at("2026-12-15 17", madrid()).unwrap();
    let found = user.memories_between(from, to, 10).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].content,
        "Thingy emailed Ana about the late arrival."
    );
    assert_eq!(found[0].kind, MemoryKind::Action);

    let day = user
        .memories_between(
            parse_at("2026-12-15", madrid()).unwrap(),
            parse_at("2026-12-16", madrid()).unwrap(),
            10,
        )
        .await
        .unwrap();
    assert_eq!(day.len(), 2);
    assert_eq!(day[0].content, "Thingy emailed Ana about the late arrival.");

    // Automatic recall puts what happened in the named span first.
    let recalled = user
        .prompt_memories(&crate::account::user::Recall {
            message: "what did I do",
            with_context: "what did I do",
            span: Some((from, to)),
            chat: uuid::Uuid::new_v4(),
            compacted: None,
        })
        .await
        .unwrap();
    assert_eq!(
        recalled[0].row.content,
        "Thingy emailed Ana about the late arrival."
    );
}

#[test]
fn a_long_chat_comes_in_pages() {
    let mut conversation = Conversation::new();

    for minute in 0..30 {
        conversation.add(at_minute(
            ConversationEntry::user("dolor sit ".repeat(MAX_STEP_CHARS / 10 - 10)),
            minute,
        ));
    }

    let view = ChatView::new(&source(&conversation, at(0), &[]));
    let first = view.read_new(1);
    let more = first.rsplit("from ").next().unwrap().trim_end_matches(']');
    let next: usize = more.parse().expect("a step number");
    assert!(next > 1 && next < 30, "{more}");
    let second = view.read_new(next);
    assert!(second.contains(&format!("[s{next}] ")));
}

#[test]
fn secrets_are_blanked_out_and_live_talk_is_read_too() {
    let conversation = chat(r#"{"successful":true,"password":"hunter2abc"}"#);
    let live = vec!["The user said: call Ana tomorrow".to_owned()];
    let view = ChatView::new(&source(&conversation, at(10), &live));
    let page = view.read_new(1);

    assert!(!page.contains("hunter2abc"), "{page}");
    assert!(
        page.contains("[s4] 2026-12-15 14:30 Live voice talk: The user said: call Ana tomorrow"),
        "{page}"
    );
    // A talk alone moves no watermark past the chat's entries.
    assert_eq!(view.last(), Some(at(12)));
}

#[tokio::test]
async fn keeper_refines_a_fact_and_can_replace_its_annotation() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    let tools = keeper_tools(&user);
    let inspect = named(&tools, "inspect_memory");
    let refine = named(&tools, "refine_memory");
    let relate = named(&tools, "set_relation");
    let observe = named(&tools, "set_observation");
    let stored = call(
        named(&tools, REMEMBER),
        json!({"text":"Ana is a designer.", "at":"2026-12-15 18", "kind":"person"}),
    )
    .await;
    let id = json!(stored_id(&stored));
    let key = json!({"id":id});

    let others = keeper_tools(&User::for_test(store, "bob"));
    assert!(
        !call(named(&others, "inspect_memory"), key.clone())
            .await
            .is_success()
    );
    let edit = json!({"id":id,"text":"Ana is a designer at Acme."});
    assert!(!call(refine, edit.clone()).await.is_success());
    assert!(call(inspect, key.clone()).await.is_success());
    assert!(
        !call(refine, json!({"id":id,"text":"x".repeat(1001)}))
            .await
            .is_success()
    );
    assert!(call(refine, edit).await.is_success());
    let row = user.memory_rows().await.unwrap().remove(0);
    assert_eq!(row.kind, MemoryKind::Person);
    assert_eq!(row.content, "Ana is a designer at Acme.");
    assert_eq!(
        user.memory_history(&row.id).await.unwrap()[0].row.content,
        "Ana is a designer."
    );

    assert!(call(inspect, key.clone()).await.is_success());
    let mut relation = json!({"id":id, "subject":{"name":"Ana","kind":"person","id":-1},"predicate":"employer","object":{"name":"Missing","kind":"organization","id":-2}});
    assert!(!call(relate, relation.clone()).await.is_success());
    relation["object"]["name"] = json!("Acme");
    assert!(!call(observe, relation.clone()).await.is_success());
    assert!(call(relate, relation).await.is_success());
    let references = call(inspect, key.clone()).await;
    assert!(references.output().contains("employer"));
    assert!(call(observe,json!({"id":id,"subject":{"name":"Ana","kind":"person","id":1},"predicate":"occupation"})).await.is_success());
    let updated = call(inspect, key).await;
    assert!(updated.output().contains("occupation"));
    assert!(!updated.output().contains("employer"));
    user.edit_memory(&row.id, "Ana retired.").await.unwrap();
    assert!(
        !call(observe, json!({"id":id,"predicate":"occupation"}))
            .await
            .is_success()
    );
}
