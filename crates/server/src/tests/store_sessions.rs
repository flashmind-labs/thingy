use super::*;
use crate::store::TitleSource;

#[tokio::test]
async fn search_finds_words_inside_messages() {
    use crate::account::user::User;
    use crate::store::{TestDb, test_chat, test_turn};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = User::for_test(store.clone(), "alice");
    let s1 = test_chat("s1");
    test_turn(
        &store,
        &UserKey::for_test("alice"),
        s1,
        "Book the \"Kimpton\" for 100%",
        1000,
    )
    .await
    .unwrap();

    let ids = |found: Vec<FoundSession>| -> Vec<String> {
        found.into_iter().map(|f| f.session.id).collect()
    };
    assert_eq!(
        ids(alice.search_sessions("\"kimpton\"", 10).await.unwrap()),
        [s1.to_string()]
    );
    assert_eq!(
        ids(alice.search_sessions("100%", 10).await.unwrap()),
        [s1.to_string()]
    );
    assert!(alice.search_sessions("10_%", 10).await.unwrap().is_empty());
    test_turn(
        &store,
        &UserKey::for_test("alice"),
        s1,
        "Add a search bar",
        2000,
    )
    .await
    .unwrap();
    let found = alice.search_sessions("kimpton bar", 10).await.unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].text.contains("Kimpton"));
    assert!(found[0].text.contains("bar"));
    assert!(
        alice
            .search_sessions("kimpton absent", 10)
            .await
            .unwrap()
            .is_empty()
    );
    let bob = User::for_test(store.clone(), "bob");
    assert!(bob.search_sessions("kimpton", 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_quiet_chat_is_kept_once_another_run_uses_it() {
    use crate::store::{CreateRun, RunStatus, TestDb, test_chat, test_turn};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let quiet = |chat, request: &'static str| {
        let store = store.clone();
        let alice = alice.clone();
        async move {
            let CreateRun::Created(run) = store
                .create_run(&alice, chat, request, "check")
                .await
                .unwrap()
            else {
                panic!("the run was not created");
            };
            store
                .finish(&alice, &run, None, RunStatus::Completed)
                .await
                .unwrap();
        }
    };

    // Another run started in the chat after the quiet one ended.
    let busy = test_chat("busy");
    quiet(busy, "req-1").await;
    let CreateRun::Created(_) = store.create_run(&alice, busy, "req-2", "hi").await.unwrap() else {
        panic!("the run was not created");
    };
    assert!(!store.delete_empty_session(&alice, busy).await.unwrap());
    assert!(store.in_chat(&alice, busy).await.unwrap());

    // Or it already shows a turn.
    let used = test_chat("used");
    quiet(used, "req-3").await;
    test_turn(&store, &alice, used, "hi", 1000).await.unwrap();
    assert!(!store.delete_empty_session(&alice, used).await.unwrap());
    assert!(store.in_chat(&alice, used).await.unwrap());

    let empty = test_chat("empty");
    quiet(empty, "req-4").await;
    assert!(store.delete_empty_session(&alice, empty).await.unwrap());
    assert!(!store.in_chat(&alice, empty).await.unwrap());
}

#[tokio::test]
async fn a_prompt_shows_while_its_run_goes_and_gives_way_to_the_turn() {
    use crate::store::{
        CreateRun, FinishedTurn, RunStatus, TestDb, TurnRecord, test_chat, test_steps,
    };
    use flashmind::core::ConversationEntry;

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let start = |chat, request: &'static str| {
        let store = store.clone();
        let alice = alice.clone();
        async move {
            let CreateRun::Created(run) = store
                .create_prompt_run(&alice, chat, request, "hi")
                .await
                .unwrap()
            else {
                panic!("the run was not created");
            };
            run
        }
    };
    let listed = || async {
        let sessions = store.sessions(&alice).await.unwrap();
        sessions.into_iter().map(|s| s.id).collect::<Vec<_>>()
    };
    let texts = |chat| {
        let store = store.clone();
        async move {
            let messages = store.chat_messages(chat).await.unwrap();
            messages
                .iter()
                .map(|m| m.text().to_owned())
                .collect::<Vec<_>>()
        }
    };

    // Listed with its prompt as soon as it starts, and found by its run.
    let s1 = test_chat("s1");
    let run = start(s1, "req-1").await;
    assert_eq!(listed().await, vec![s1.to_string()]);
    assert_eq!(texts(s1).await, ["hi"]);
    assert_eq!(
        store.active_run(&alice, s1).await.unwrap(),
        Some(run.clone())
    );
    // Every running chat of the user's, and none of anyone else's.
    assert_eq!(
        store.active_runs(&alice).await.unwrap(),
        std::slice::from_ref(&run)
    );
    let bob = UserKey::for_test("bob");
    assert!(store.active_runs(&bob).await.unwrap().is_empty());

    // The finished turn holds the prompt once.
    let mut turn = Conversation::new();
    turn.add(ConversationEntry::user("hi"));
    turn.add(ConversationEntry::assistant("re: hi"));
    let steps = test_steps(&turn);
    let finished = FinishedTurn {
        context: &turn,
        prompt_tokens: Some(0),
        steps: &steps,
        stands_alone: false,
        bump: true,
        carried: TurnRecord::default(),
        thoughts: &[],
    };
    store
        .finish(&alice, &run, Some(finished), RunStatus::Completed)
        .await
        .unwrap();
    assert_eq!(texts(s1).await, ["hi", "re: hi"]);
    assert_eq!(store.active_run(&alice, s1).await.unwrap(), None);
    assert!(store.active_runs(&alice).await.unwrap().is_empty());

    // A first run that saved nothing takes its prompt and listing along.
    let s2 = test_chat("s2");
    let run = start(s2, "req-2").await;
    store
        .finish(&alice, &run, None, RunStatus::Failed)
        .await
        .unwrap();
    assert!(texts(s2).await.is_empty());
    assert_eq!(listed().await, vec![s1.to_string()]);

    // So does one a restart cut off.
    let s3 = test_chat("s3");
    start(s3, "req-3").await;
    store.recover().await.unwrap();
    assert!(texts(s3).await.is_empty());
    assert_eq!(listed().await, vec![s1.to_string()]);
}

#[tokio::test]
async fn a_first_run_that_saved_nothing_leaves_no_titled_chat_behind() {
    use crate::protocol::Update;
    use crate::store::{CreateRun, RunStatus, SessionRef, TestDb, test_chat, test_turn};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let start = |chat, request: &'static str| {
        let store = store.clone();
        let alice = alice.clone();
        async move {
            let CreateRun::Created(run) = store
                .create_prompt_run(&alice, chat, request, "hi")
                .await
                .unwrap()
            else {
                panic!("the run was not created");
            };
            // Named from its first message while the run went on.
            let session = SessionRef {
                user: alice.as_ref().to_owned(),
                id: chat,
            };
            assert!(
                store
                    .set_generated_title(&session, "Greeting", TitleSource::Provisional)
                    .await
                    .unwrap()
            );
            run
        }
    };

    // Stopped before it saved a turn, as live mode stops a stray word: the
    // chat goes, and the apps' copies are told, rather than keep a title with
    // no message to date it by.
    let stopped = test_chat("stopped");
    let run = start(stopped, "req-1").await;
    store
        .finish(&alice, &run, None, RunStatus::Cancelled)
        .await
        .unwrap();
    assert!(!store.in_chat(&alice, stopped).await.unwrap());
    let page = store.updates_page(&alice, 0).await.unwrap();
    assert!(
        page.updates
            .iter()
            .any(|u| matches!(u, Update::ChatDeleted { chat_id, .. } if *chat_id == stopped))
    );

    // A failed run in a chat that already has turns keeps it.
    let used = test_chat("used");
    test_turn(&store, &alice, used, "lunch", 1000)
        .await
        .unwrap();
    let run = start(used, "req-2").await;
    store
        .finish(&alice, &run, None, RunStatus::Failed)
        .await
        .unwrap();
    assert!(store.in_chat(&alice, used).await.unwrap());

    // So does a completed run that showed nothing, like a quiet routine's.
    let quiet = test_chat("quiet");
    let run = start(quiet, "req-3").await;
    store
        .finish(&alice, &run, None, RunStatus::Completed)
        .await
        .unwrap();
    assert!(store.in_chat(&alice, quiet).await.unwrap());
}

#[tokio::test]
async fn titles_count_characters_not_bytes() {
    use crate::store::{TestDb, test_chat, test_turn};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let s1 = test_chat("s1");
    test_turn(&store, &alice, s1, "hi", 1000).await.unwrap();
    assert!(
        store
            .rename_session(&alice, s1, &"é".repeat(200))
            .await
            .unwrap()
    );
    assert!(
        store
            .rename_session(&alice, s1, &"é".repeat(201))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn delete_turn_finds_the_turn_by_its_time() {
    use crate::store::{StoredMessage, TestDb, test_chat, test_turn};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let s1 = test_chat("s1");

    for (at, prompt) in [(1000, "one"), (2000, "two"), (3000, "three")] {
        test_turn(&store, &alice, s1, prompt, at).await.unwrap();
    }

    let contents = |messages: Vec<StoredMessage>| -> Vec<String> {
        messages.iter().map(|m| m.text().to_owned()).collect()
    };

    assert_eq!(
        store
            .delete_turn(&alice, s1, 1500, TurnsToDelete::One)
            .await
            .unwrap(),
        DeletedTurn::NotFound
    );
    assert_eq!(
        store
            .delete_turn(&alice, s1, 2000, TurnsToDelete::One)
            .await
            .unwrap(),
        DeletedTurn::Deleted
    );
    assert_eq!(
        contents(store.chat_messages(s1).await.unwrap()),
        ["one", "re: one", "three", "re: three"]
    );
    assert_eq!(
        store
            .delete_turn(&alice, s1, 1000, TurnsToDelete::Onward)
            .await
            .unwrap(),
        DeletedTurn::Deleted
    );
    assert!(store.chat_messages(s1).await.unwrap().is_empty());
}

/// Chat `chat` with turns at 1000, 2000 and 3000, the first two compacted into a summary.
async fn compacted_chat(store: &Store, chat: Uuid) -> UserKey {
    use crate::store::test_turn;

    let alice = UserKey::for_test("alice");

    for (at, prompt) in [(1000, "one"), (2000, "two"), (3000, "three")] {
        test_turn(store, &alice, chat, prompt, at).await.unwrap();
    }

    let mut context = store
        .context(&alice, chat)
        .await
        .unwrap()
        .unwrap()
        .conversation;
    let summary = ConversationEntry {
        kind: EntryKind::Developer {
            content: "summary of one and two".into(),
            tag: Some("summary".into()),
            metadata: None,
        },
        timestamp: Utc::now(),
    };
    // The reply to "two" outlives its prompt, as when compaction cuts within a turn.
    let mut system = ConversationEntry::system("standing instructions");
    system.timestamp = DateTime::from_timestamp_millis(500).unwrap();
    context.entries_mut().splice(..3, [system, summary]);
    sqlx::query("UPDATE sessions SET context = $2 WHERE chat_id = $1")
        .bind(chat)
        .bind(serde_json::to_string(&context).unwrap())
        .execute(store.pool())
        .await
        .unwrap();
    alice
}

async fn context_text(store: &Store, user: &UserKey, chat: Uuid) -> String {
    let context = store.context(user, chat).await.unwrap().unwrap();
    serde_json::to_string(&context.conversation).unwrap()
}

#[tokio::test]
async fn deleting_from_a_compacted_turn_drops_the_later_turns_from_the_context() {
    use crate::store::{TestDb, test_chat};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let chat = test_chat("compacted");
    let alice = compacted_chat(&store, chat).await;

    let deleted = store
        .delete_turn(&alice, chat, 2000, TurnsToDelete::Onward)
        .await
        .unwrap();

    assert_eq!(deleted, DeletedTurn::Deleted);
    let left = context_text(&store, &alice, chat).await;
    assert!(left.contains("summary of one and two"));
    assert!(
        !left.contains("re: two") && !left.contains("three"),
        "{left}"
    );
}

#[tokio::test]
async fn deleting_every_turn_of_a_chat_drops_its_summary_too() {
    use crate::store::{TestDb, test_chat};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let chat = test_chat("emptied");
    let alice = compacted_chat(&store, chat).await;

    store
        .delete_turn(&alice, chat, 1000, TurnsToDelete::Onward)
        .await
        .unwrap();

    let left = context_text(&store, &alice, chat).await;
    assert!(
        !left.contains("summary of one") && !left.contains("three"),
        "{left}"
    );
    assert!(left.contains("standing instructions"), "{left}");
}

#[tokio::test]
async fn the_memory_watermark_only_moves_forward_and_only_for_members() {
    use crate::store::{TestDb, test_chat, test_turn};
    use chrono::TimeZone;

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let chat = test_chat("watermark");
    test_turn(&store, &UserKey::for_test("alice"), chat, "hi", 1000)
        .await
        .unwrap();
    let alice = SessionRef {
        user: "alice".into(),
        id: chat,
    };
    let at = |hour| Utc.with_ymd_and_hms(2026, 12, 15, hour, 0, 0).unwrap();

    assert_eq!(store.memory_watermark(&alice).await.unwrap(), None);
    store
        .advance_memory_watermark(&alice, at(14))
        .await
        .unwrap();
    assert_eq!(store.memory_watermark(&alice).await.unwrap(), Some(at(14)));
    store
        .advance_memory_watermark(&alice, at(13))
        .await
        .unwrap();
    assert_eq!(store.memory_watermark(&alice).await.unwrap(), Some(at(14)));
    store
        .advance_memory_watermark(&alice, at(15))
        .await
        .unwrap();
    assert_eq!(store.memory_watermark(&alice).await.unwrap(), Some(at(15)));

    let bob = SessionRef {
        user: "bob".into(),
        id: chat,
    };
    store.advance_memory_watermark(&bob, at(18)).await.unwrap();
    assert_eq!(store.memory_watermark(&bob).await.unwrap(), None);
    assert_eq!(store.memory_watermark(&alice).await.unwrap(), Some(at(15)));

    // Setting where memory starts never moves a mark already there.
    store.init_memory_watermark(&alice, at(9)).await.unwrap();
    assert_eq!(store.memory_watermark(&alice).await.unwrap(), Some(at(15)));
    let fresh = test_chat("fresh");
    test_turn(&store, &UserKey::for_test("alice"), fresh, "hi", 1000)
        .await
        .unwrap();
    let fresh = SessionRef {
        user: "alice".into(),
        id: fresh,
    };
    store.init_memory_watermark(&fresh, at(9)).await.unwrap();
    assert_eq!(store.memory_watermark(&fresh).await.unwrap(), Some(at(9)));
}

#[tokio::test]
async fn a_scheduled_run_shows_its_separator_while_running_and_gives_way_on_finish() {
    use crate::store::{
        CreateRun, FinishedTurn, RunStatus, StoredBody, TestDb, TurnRecord, test_chat,
    };

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let chat = test_chat("routine-live");

    let CreateRun::Created(run) = store
        .create_scheduled_run_for_bot(&alice, chat, "req-1", "Check inbox", "Morning check", None)
        .await
        .unwrap()
    else {
        panic!("the scheduled run was not created");
    };

    assert_eq!(run.scheduled.as_deref(), Some("Morning check"));
    assert_eq!(
        store.active_run(&alice, chat).await.unwrap(),
        Some(run.clone())
    );
    assert_eq!(
        store.active_runs(&alice).await.unwrap(),
        std::slice::from_ref(&run)
    );

    let messages = store.chat_messages(chat).await.unwrap();
    assert_eq!(messages.len(), 1);
    assert!(matches!(
        &messages[0].body,
        StoredBody::Scheduled { label, .. } if label == "Morning check"
    ));

    // A stranded scheduled opener is not mistaken for a user prompt on recovery.
    let stranded = store.stranded().await.unwrap();
    assert_eq!(stranded.len(), 1);
    assert!(stranded[0].prompt.is_none());

    // Finishing silently removes the temporary scheduled opener.
    let empty = Conversation::new();
    let quiet = FinishedTurn {
        context: &empty,
        prompt_tokens: None,
        steps: &[],
        stands_alone: true,
        bump: false,
        carried: TurnRecord::default(),
        thoughts: &[],
    };
    store
        .finish(&alice, &run, Some(quiet), RunStatus::Completed)
        .await
        .unwrap();
    assert!(store.chat_messages(chat).await.unwrap().is_empty());
    assert_eq!(store.active_run(&alice, chat).await.unwrap(), None);

    // Recovery after a restart also drops a running scheduled opener.
    let chat2 = test_chat("routine-recover");
    store
        .create_scheduled_run_for_bot(&alice, chat2, "req-2", "Check status", "Status", None)
        .await
        .unwrap();
    assert_eq!(store.chat_messages(chat2).await.unwrap().len(), 1);
    store.recover().await.unwrap();
    assert!(store.chat_messages(chat2).await.unwrap().is_empty());
}

#[tokio::test]
async fn session_sync_pages_and_only_returns_missing_turns() {
    use crate::{
        account::user::User,
        protocol::SyncSession,
        store::{TestDb, test_chat, test_turn},
    };
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = User::for_test(store.clone(), "alice");
    let bob = User::for_test(store.clone(), "bob");
    let key = UserKey::for_test("alice");
    let id = test_chat("sync");
    let mut request = SyncSession {
        id,
        before: None,
        known: vec![],
    };

    for n in 1..=51 {
        test_turn(&store, &key, id, "prompt", n * 1000)
            .await
            .unwrap();
    }

    assert!(bob.sync_session(request.clone()).await.unwrap().is_none());
    let page = alice.sync_session(request.clone()).await.unwrap().unwrap();
    assert!(page.more);
    assert_eq!(page.turns.len(), 50);
    assert!(
        page.turns
            .iter()
            .all(|t| t.entries.as_ref().unwrap().len() == 2)
    );
    let before = page.turns[0].revision.id;
    request.known = page.turns.into_iter().map(|t| t.revision).collect();
    let same = alice.sync_session(request.clone()).await.unwrap().unwrap();
    assert!(same.turns.iter().all(|t| t.entries.is_none()));

    let older = alice
        .sync_session(SyncSession {
            id,
            before: Some(before),
            known: vec![],
        })
        .await
        .unwrap()
        .unwrap();
    assert!(!older.more);
    assert_eq!(older.turns.len(), 1);
    test_turn(&store, &key, id, "new", 52000).await.unwrap();
    let delta = alice.sync_session(request.clone()).await.unwrap().unwrap();
    assert!(delta.turns[49].entries.is_some());
    assert!(delta.turns[..49].iter().all(|t| t.entries.is_none()));

    store
        .delete_turn(&key, id, 51000, TurnsToDelete::One)
        .await
        .unwrap();
    let deleted = alice.sync_session(request.clone()).await.unwrap().unwrap();
    assert!(
        deleted
            .turns
            .iter()
            .all(|t| t.revision != request.known[49])
    );
}
