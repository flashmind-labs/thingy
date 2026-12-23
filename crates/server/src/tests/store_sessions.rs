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
        turns: None,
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
            turns: None,
        })
        .await
        .unwrap()
        .unwrap();
    assert!(!older.more);
    assert_eq!(older.turns.len(), 1);

    let short = alice
        .sync_session(SyncSession {
            id,
            before: Some(before),
            known: vec![],
            turns: Some(0),
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(short.turns.len(), 1);
    let short = alice
        .sync_session(SyncSession {
            id,
            before: None,
            known: vec![],
            turns: Some(10),
        })
        .await
        .unwrap()
        .unwrap();
    assert!(short.more);
    assert_eq!(
        short
            .turns
            .iter()
            .map(|t| t.revision.clone())
            .collect::<Vec<_>>(),
        request.known[40..]
    );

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

#[tokio::test]
async fn an_archived_chat_stays_listed_and_a_new_prompt_restores_it() {
    use crate::{
        protocol::Update,
        store::{CreateRun, TestDb, test_chat, test_turn},
    };

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let bob = UserKey::for_test("bob");
    let chat = test_chat("s1");
    test_turn(&store, &alice, chat, "Find the Kimpton", 1000)
        .await
        .unwrap();

    assert!(!store.archive_session(&bob, chat, true).await.unwrap());

    let before = store.updates_page(&alice, 0).await.unwrap().last;
    assert!(store.archive_session(&alice, chat, true).await.unwrap());

    // Released apps list with these, and must keep every chat.
    for listed in [
        store.sessions(&alice).await.unwrap(),
        store.chats(&alice).await.unwrap(),
    ] {
        assert_eq!(listed.len(), 1);
        assert!(listed[0].archived);
    }

    let found = store
        .search_sessions(&alice, "kimpton", 10, Listing::Chats)
        .await
        .unwrap();
    assert!(found[0].session.archived);
    assert!(found[0].text.contains("Kimpton"));

    // Other devices hear of it.
    let archived = |updates: Vec<Update>| {
        updates.into_iter().find_map(|update| match update {
            Update::Chat { chat, .. } => Some(chat.archived),
            _ => None,
        })
    };
    let page = store.updates_page(&alice, before).await.unwrap();
    assert_eq!(archived(page.updates), Some(true));

    let run = store
        .create_prompt_run(&alice, chat, "again", "And the price?")
        .await
        .unwrap();
    assert!(matches!(run, CreateRun::Created(_)));
    assert!(!store.sessions(&alice).await.unwrap()[0].archived);

    let restored = store.updates_page(&alice, page.last).await.unwrap();
    assert_eq!(archived(restored.updates), Some(false));
}

#[tokio::test]
async fn a_message_sent_into_a_run_restores_its_chat() {
    use crate::store::{CreateRun, TestDb, test_chat};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let chat = test_chat("s1");
    let CreateRun::Created(run) = store
        .create_prompt_run(&alice, chat, "req", "hi")
        .await
        .unwrap()
    else {
        panic!("the run was not created");
    };

    store.archive_session(&alice, chat, true).await.unwrap();
    store
        .restore_run_chat(&UserKey::for_test("bob"), &run.id)
        .await
        .unwrap();
    assert!(store.sessions(&alice).await.unwrap()[0].archived);

    store.restore_run_chat(&alice, &run.id).await.unwrap();
    assert!(!store.sessions(&alice).await.unwrap()[0].archived);
}

#[tokio::test]
async fn a_routine_run_leaves_its_chat_archived() {
    use crate::store::{CreateRun, TestDb, test_chat, test_turn};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let chat = test_chat("s1");
    test_turn(&store, &alice, chat, "Check the mail daily", 1000)
        .await
        .unwrap();
    store.archive_session(&alice, chat, true).await.unwrap();

    let run = store
        .create_scheduled_run_for_bot(&alice, chat, "req", "Check the mail", "Mail", None)
        .await
        .unwrap();

    assert!(matches!(run, CreateRun::Created(_)));
    assert!(store.sessions(&alice).await.unwrap()[0].archived);
}

#[tokio::test]
async fn a_chat_can_be_marked_unread_again_by_its_owner_only() {
    use crate::store::{TestDb, test_chat, test_turn};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let bob = UserKey::for_test("bob");
    let chat = test_chat("kept");

    test_turn(&store, &alice, chat, "hi", 1000).await.unwrap();
    store.read_session(&alice, chat).await.unwrap();

    assert!(!store.unread_session(&bob, chat).await.unwrap());
    assert!(!store.sessions(&alice).await.unwrap()[0].unread);
    assert!(store.unread_session(&alice, chat).await.unwrap());
    assert!(store.sessions(&alice).await.unwrap()[0].unread);
}

#[tokio::test]
async fn idle_chats_are_archived_unless_something_keeps_them() {
    use crate::store::{CreateRun, TestDb, test_chat, test_turn};
    use chrono::{Duration, Utc};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let [idle, pinned, unread, running] = ["idle", "pinned", "unread", "running"].map(test_chat);

    let [routine, webhook, alert, asking] =
        ["routine", "webhook", "alert", "asking"].map(test_chat);

    for chat in [idle, pinned, unread, routine, webhook, alert, asking] {
        test_turn(&store, &alice, chat, "hi", 1000).await.unwrap();
        store.read_session(&alice, chat).await.unwrap();
    }

    store.pin_session(&alice, pinned, true).await.unwrap();
    sqlx::query("UPDATE chat_members SET unread = TRUE WHERE chat_id = $1")
        .bind(unread)
        .execute(&store.pool)
        .await
        .unwrap();
    for (chat, keeps) in [
        (
            routine,
            "INSERT INTO crons (user_id, id, label, prompt, schedule, chat_id)
             VALUES ('alice', 'c', 'Brief', 'Brief me', '0 8 * * *', $1)",
        ),
        (
            webhook,
            "INSERT INTO webhooks (id, user_id, name, token, chat_id)
             VALUES ('w', 'alice', 'Hook', 't', $1::uuid::text)",
        ),
        (
            alert,
            "INSERT INTO chat_alerts (chat_id, source, text) VALUES ($1, 'mail', 'New')",
        ),
        (
            asking,
            "INSERT INTO messages (chat_id, role, content) VALUES ($1, 'approval', '{}')",
        ),
    ] {
        sqlx::query(keeps)
            .bind(chat)
            .execute(&store.pool)
            .await
            .unwrap();
    }

    let run = store
        .create_prompt_run(&alice, running, "req", "hi")
        .await
        .unwrap();
    assert!(matches!(run, CreateRun::Created(_)));

    let past = Utc::now() - Duration::hours(1);
    assert_eq!(store.archive_idle(past).await.unwrap(), 0);

    let later = Utc::now() + Duration::hours(1);
    assert_eq!(store.archive_idle(later).await.unwrap(), 1);
    let archived: Vec<String> = store
        .sessions(&alice)
        .await
        .unwrap()
        .into_iter()
        .filter(|session| session.archived)
        .map(|session| session.id)
        .collect();
    assert_eq!(archived, [idle.to_string()]);

    // A restored chat is not idle from before it was restored.
    let cutoff = Utc::now();
    store.archive_session(&alice, idle, false).await.unwrap();
    assert_eq!(store.archive_idle(cutoff).await.unwrap(), 0);
}
