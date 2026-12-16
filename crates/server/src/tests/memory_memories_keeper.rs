use super::*;
use crate::{memory::memories::Turn, store::TestDb};
use chrono::{TimeZone, Utc};
use flashmind::core::CancellationToken;

fn madrid() -> Tz {
    "Europe/Madrid".parse().expect("a zone")
}

async fn call(tool: &dyn Tool, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call", args, None, &cancel))
        .await
        .expect("the store answers")
}

#[test]
fn the_task_gives_local_times_and_the_zone() {
    let exchange = Exchange {
        session_id: "chat".to_owned(),
        started: Utc.with_ymd_and_hms(2026, 12, 15, 13, 5, 0).unwrap(),
        ended: Utc.with_ymd_and_hms(2026, 12, 15, 13, 7, 0).unwrap(),
        zone: madrid(),
        earlier: Vec::new(),
        latest: Turn {
            message: "Email Ana that I will be late".to_owned(),
            reply: "Sent.".to_owned(),
            actions: vec!["Sent an email to Ana: Running late".to_owned()],
            did: Vec::new(),
        },
    };
    let task = task(&exchange, &[]);
    assert!(
        task.contains("Turn started: Tuesday 2026-12-15 14:05"),
        "{task}"
    );
    assert!(
        task.contains("Turn ended: Tuesday 2026-12-15 14:07"),
        "{task}"
    );
    assert!(task.contains("User's time zone: Europe/Madrid"), "{task}");
    assert!(
        task.contains("Thingy did:\n- Sent an email to Ana"),
        "{task}"
    );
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
    let (tools, changes) = tools(&user, madrid(), "chat", &[]);
    let (remember, forget) = (tools[0].as_ref(), tools[1].as_ref());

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
    assert_eq!(
        changes(),
        Changes {
            stored: 1,
            replaced: 1,
            forgotten: 1
        }
    );
}

#[tokio::test]
async fn records_stay_after_their_days_and_are_found_by_time() {
    let db = TestDb::new().await.expect("test database");
    let user = User::for_test(db.store().await.expect("store"), "alice");
    let (tools, _) = tools(&user, madrid(), "chat", &[]);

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
        let stored = call(
            tools[0].as_ref(),
            json!({"text": text, "at": at, "kind": kind}),
        )
        .await;
        assert!(stored.is_success(), "{}", stored.output());
    }

    // Done again on another day, it is a second record rather than an update.
    let again = call(
        tools[0].as_ref(),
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
        .prompt_memories("what did I do", Some((from, to)))
        .await
        .unwrap();
    assert_eq!(
        recalled[0].row.content,
        "Thingy emailed Ana about the late arrival."
    );
}

#[test]
fn the_task_reads_every_step_when_the_turn_has_them() {
    let exchange = Exchange {
        session_id: "chat".to_owned(),
        started: Utc.with_ymd_and_hms(2026, 12, 15, 13, 5, 0).unwrap(),
        ended: Utc.with_ymd_and_hms(2026, 12, 15, 13, 7, 0).unwrap(),
        zone: madrid(),
        earlier: Vec::new(),
        latest: Turn {
            message: "Archive Ana's emails".to_owned(),
            reply: "Done.".to_owned(),
            actions: vec!["Gmail: add label".to_owned()],
            did: vec!["14:06 22 times, all done: Gmail: add label to email".to_owned()],
        },
    };
    let task = task(&exchange, &[]);
    assert!(
        task.contains("Thingy did:\n- 14:06 22 times, all done: Gmail"),
        "{task}"
    );
    assert!(!task.contains("- Gmail: add label\n"), "{task}");
}
