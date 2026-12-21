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

#[test]
fn the_kinds_offered_are_the_ones_accepted() {
    let user = MemoryKind::VARIANTS;
    assert!(
        user.contains(&"person") && user.contains(&"decision"),
        "{user:?}"
    );

    for kind in user {
        assert!(kind.parse::<MemoryKind>().is_ok());
    }
}

#[test]
fn at_reads_the_local_hour() {
    let at = parse_at("2026-12-15 18", madrid()).unwrap();
    assert_eq!(at, Utc.with_ymd_and_hms(2026, 12, 15, 17, 0, 0).unwrap());
    assert_eq!(parse_at("2026-12-15T18:30", madrid()).unwrap(), at);
    assert!(parse_at("yesterday", madrid()).is_err());
}

#[tokio::test]
async fn remembers_replaces_and_forgets_keeping_history() {
    let db = TestDb::new().await.expect("test database");
    let user = User::for_test(db.store().await.expect("store"), "alice");
    let tools = keeper_tools(&user);
    let (remember, forget) = (named(&tools, REMEMBER), named(&tools, FORGET));

    let stored = call(
        remember,
        json!({"text": "Ana, the user's sister, lives in Porto.", "at": "2026-12-15 18", "kind": "person"}),
    )
    .await;
    assert!(stored.is_success(), "{}", stored.output());
    let id = serde_json::from_str::<Value>(&stored.output()).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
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
fn the_new_part_reads_as_a_chat_between_the_user_and_thingy_with_local_times() {
    let conversation = chat(r#"{"successful":true}"#);
    let view = ChatView::new(&source(&conversation, at(10), &[]));
    let page = view.read_new(1);

    assert!(
        page.contains("[s1] 2026-12-15 14:10 User: Email her that I will be late"),
        "{page}"
    );
    assert!(
        page.contains("[s2] 2026-12-15 14:11 Thingy did: GMAIL_SEND_EMAIL with {"),
        "{page}"
    );
    assert!(page.contains("ana@example.com"), "{page}");
    assert!(
        page.contains("[s3] 2026-12-15 14:12 Thingy: Sent."),
        "{page}"
    );
    assert!(page.ends_with("[end of the chat]"), "{page}");
    // The turn before the watermark is only context.
    assert!(!page.contains("My sister"), "{page}");
    let earlier = view.read_earlier(3);
    assert!(earlier.contains("already remembered"), "{earlier}");
    assert!(
        earlier.contains("User: My sister is Ana.\nThingy: Noted."),
        "{earlier}"
    );
    assert_eq!(view.last(), Some(at(12)));
}

#[test]
fn a_long_result_is_cut_in_the_page_and_read_whole_by_its_step() {
    let result = "lorem ipsum ".repeat(MAX_STEP_CHARS / 5);
    let conversation = chat(&result);
    let view = ChatView::new(&source(&conversation, at(10), &[]));
    let page = view.read_new(1);

    assert!(page.contains("read_step s2 shows them"), "cut note missing");
    assert!(!page.contains(&result), "the page holds the whole result");
    let whole = view.read_step("s2", 0).unwrap();
    assert!(whole.contains(&result));
    assert!(view.read_step("s9", 0).is_err());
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

#[test]
fn nothing_new_after_the_watermark_is_nothing_to_read() {
    let conversation = chat("{}");
    let view = ChatView::new(&source(&conversation, mark_after(at(12)), &[]));
    assert!(view.is_empty());
    assert!(mark_after(at(12)) > at(12));
}

#[test]
fn the_first_message_is_short_and_points_at_read_new() {
    let text = task(madrid(), at(13), &[]);
    assert!(text.contains("Now: Tuesday 2026-12-15 14:13"), "{text}");
    assert!(text.contains("User's time zone: Europe/Madrid"), "{text}");
    assert!(text.contains("read_new"), "{text}");
}

#[tokio::test]
async fn a_near_copy_is_known_and_a_stay_replaces_where_the_user_is() {
    let db = TestDb::new().await.expect("test database");
    let user = User::for_test(db.store().await.expect("store"), "alice");
    let tools = keeper_tools(&user);
    let remember = named(&tools, REMEMBER);
    let id_of = |result: &ToolResult| {
        serde_json::from_str::<Value>(&result.output()).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    let home = call(
        remember,
        json!({"text": "The user lives at 4 Elm Street in Oslo.", "at": "2026-12-15 18", "kind": "fact"}),
    )
    .await;
    let home = id_of(&home);
    let again = call(
        remember,
        json!({"text": "The user lives in Oslo at 4 Elm Street.", "at": "2026-12-16 10", "kind": "fact"}),
    )
    .await;
    let again: Value = serde_json::from_str(&again.output()).unwrap();
    assert_eq!(again["stored"], false, "{again}");
    assert_eq!(again["already_known"]["id"], home.as_str());

    let away = call(
        remember,
        json!({"text": "The user is not living in Europe now.", "at": "2026-12-16 10", "kind": "fact"}),
    )
    .await;
    let away = id_of(&away);
    let rome = call(
        remember,
        json!({"text": "The user is in Europe now: Rome.", "at": "2026-12-18 10", "kind": "fact",
               "valid_from": "2026-12-18", "valid_until": "2027-01-09"}),
    )
    .await;
    let rome: Value = serde_json::from_str(&rome.output()).unwrap();
    assert_eq!(rome["related"][0]["id"], away.as_str(), "{rome}");
    let rome_id = rome["id"].as_str().unwrap().to_owned();
    let forget = named(&tools, FORGET);
    let forgotten = call(forget, json!({"id": rome_id, "reason": "stored again"})).await;
    assert!(forgotten.is_success());

    let replaced = call(
        remember,
        json!({"text": "The user is in Rome from 2026-12-18 to 2027-01-09.", "at": "2026-12-18 10",
               "kind": "fact", "valid_from": "2026-12-18", "valid_until": "2027-01-09",
               "replaces": away, "reason": "the user is in Rome for the holidays"}),
    )
    .await;
    assert!(replaced.is_success(), "{}", replaced.output());

    let rows = user.memory_rows().await.unwrap();
    assert_eq!(rows.len(), 2);
    let stay = rows.iter().find(|row| row.id == away).unwrap();
    assert_eq!(
        stay.content,
        "The user is in Rome from 2026-12-18 to 2027-01-09."
    );
    assert_eq!(
        stay.valid,
        Validity {
            from: NaiveDate::from_ymd_opt(2026, 12, 18),
            until: NaiveDate::from_ymd_opt(2027, 1, 9),
        }
    );
    let history = user.memory_history(&away).await.unwrap();
    assert_eq!(
        history[0].row.content,
        "The user is not living in Europe now."
    );
    assert!(rows.iter().any(|row| row.id == home));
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
    let id = serde_json::from_str::<Value>(&stored.output()).unwrap()["id"].clone();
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

#[tokio::test]
async fn keeper_stores_and_merges_refs_and_rejects_bad_refs() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let tools = keeper_tools(&user);
    let remember = named(&tools, REMEMBER);

    // Rejects unknown fields inside a ref item.
    let bad = call(
        remember,
        json!({
            "text": "Thingy filed the receipt.",
            "at": "2026-12-16 10",
            "kind": "action",
            "refs": [{"kind": "email", "id": "m-1", "extra": "nope"}]
        }),
    )
    .await;
    assert!(!bad.is_success());

    let stored = call(
        remember,
        json!({
            "text": "Thingy emailed Acme about the invoice.",
            "at": "2026-12-16 10",
            "kind": "action",
            "refs": [
                {"kind": "email", "source": "fastmail", "id": "M900", "label": "work@example.com"},
                {"kind": "mcp", "source": "fastmail", "id": "thread-7"}
            ]
        }),
    )
    .await;
    assert!(stored.is_success(), "{}", stored.output());
    let id = serde_json::from_str::<Value>(&stored.output()).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let replaced = call(
        remember,
        json!({
            "text": "Thingy emailed Acme about the invoice and logged the ticket.",
            "at": "2026-12-16 11",
            "kind": "action",
            "replaces": id,
            "reason": "added ticket",
            "refs": [
                {"kind": "mcp", "source": "linear", "id": "OPS-9"}
            ]
        }),
    )
    .await;
    assert!(replaced.is_success(), "{}", replaced.output());

    let rows = user.memory_rows().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].refs.len(), 3, "{:?}", rows[0].refs);
    assert!(rows[0].refs.iter().any(|r| {
        r.kind == crate::store::MemoryRefKind::Email
            && r.source.as_deref() == Some("fastmail")
            && r.id == "M900"
    }));
    assert!(rows[0].refs.iter().any(|r| {
        r.kind == crate::store::MemoryRefKind::Mcp
            && r.source.as_deref() == Some("linear")
            && r.id == "OPS-9"
    }));
}
