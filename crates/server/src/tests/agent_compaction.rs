use super::*;
use crate::account::user::{User, UserKey};
use crate::store::{CreateRun, FinishedTurn, RunStatus, TestDb, test_chat, test_steps};
use async_trait::async_trait;
use flashmind::{
    core::{Conversation, ConversationEntry},
    types::{CompletionRequest, CompletionStream, FinishReason, Provider, StreamEvent},
};
use uuid::Uuid;

struct SummaryStub;

#[async_trait]
impl LlmProvider for SummaryStub {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _: CompletionRequest) -> CompletionStream {
        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta("## Goal\nPlan a trip.".into()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

fn long_chat() -> Conversation {
    let mut chat = Conversation::with_system("system");

    for turn in 0..4 {
        chat.add(ConversationEntry::user(format!(
            "turn {turn} {}",
            "x".repeat(25_000)
        )));
        chat.add(ConversationEntry::assistant(format!("reply {turn}")));
    }

    chat
}

async fn save(store: &Store, name: &str, tokens: u32) -> SessionRef {
    save_chat(store, name, &long_chat(), tokens).await
}

async fn save_chat(store: &Store, name: &str, chat: &Conversation, tokens: u32) -> SessionRef {
    let session = test_chat(name);
    let CreateRun::Created(run) = User::for_test(store.clone(), "alice")
        .create_run(session, &format!("req-{name}"), "hi")
        .await
        .unwrap()
    else {
        panic!("run was not created");
    };
    let steps = test_steps(chat);
    let turn = FinishedTurn {
        context: chat,
        prompt_tokens: Some(tokens),
        steps: &steps,
        stands_alone: false,
        bump: true,
        carried: Default::default(),
        thoughts: &[],
    };
    User::for_test(store.clone(), "alice")
        .finish(&run, Some(turn), RunStatus::Completed)
        .await
        .unwrap();
    SessionRef {
        user: "alice".into(),
        id: session,
    }
}

async fn make_idle(store: &Store, session: Uuid) {
    sqlx::query("UPDATE chats SET updated_at='2000-01-01T00:00:00Z' WHERE id=$1")
        .bind(session)
        .execute(store.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn compacts_only_long_idle_sessions_and_keeps_the_messages() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let model: Model = "openai:test".parse().unwrap();
    let models = ModelChoices::only(model.clone());
    let stub = SummaryStub;
    let summarizer = || Summarizer {
        provider: &stub,
        models: &models,
        default: &model,
        summary: None,
    };

    let long_idle = save(&store, "long-idle", 150_000).await;
    let long_active = save(&store, "long-active", 150_000).await;
    let short_idle = save(&store, "short-idle", 50_000).await;
    make_idle(&store, long_idle.id).await;
    make_idle(&store, short_idle.id).await;

    compact_idle(&store, summarizer()).await;

    let context = |s: SessionRef| {
        let store = store.clone();
        async move {
            User::for_test(store.clone(), &s.user)
                .context(s.id)
                .await
                .unwrap()
                .unwrap()
                .conversation
        }
    };
    let compacted = context(long_idle.clone()).await;
    assert!(compacted.entries().iter().any(|e| e.is_summary()));
    assert!(compacted.entries().len() < long_chat().entries().len());
    // The two newest turns are kept verbatim after the summary.
    assert_eq!(compacted.entries().last().unwrap().content(), "reply 3");

    // The apps still get every message.
    let messages = store.chat_messages(long_idle.id).await.unwrap();
    assert_eq!(messages.len(), test_steps(&long_chat()).len());

    for untouched in [long_active, short_idle] {
        let context = context(untouched).await;
        assert!(!context.entries().iter().any(|e| e.is_summary()));
    }

    // Compacting resets the token count, so the next sweep leaves it alone.
    let picked = store
        .sessions_to_compact(default_floor(), IDLE_BEFORE_COMPACT)
        .await
        .unwrap();
    assert!(picked.is_empty());
}

#[tokio::test]
async fn a_run_during_compaction_wins() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let session = save(&store, "busy", 40_000).await;
    let before = User::for_test(store.clone(), &session.user)
        .context(session.id)
        .await
        .unwrap()
        .unwrap();

    // A new turn lands after the sweep read the context.
    let mut newer = long_chat();
    newer.add(ConversationEntry::user("one more"));
    let CreateRun::Created(run) = User::for_test(store.clone(), "alice")
        .create_run(session.id, "req-busy-2", "one more")
        .await
        .unwrap()
    else {
        panic!("run was not created");
    };
    let steps = test_steps(&newer);
    let turn = FinishedTurn {
        context: &newer,
        prompt_tokens: Some(40_000),
        steps: &steps[steps.len() - 1..],
        stands_alone: false,
        bump: true,
        carried: Default::default(),
        thoughts: &[],
    };
    User::for_test(store.clone(), "alice")
        .finish(&run, Some(turn), RunStatus::Completed)
        .await
        .unwrap();

    let replaced = store
        .save_compacted(&session, &before, &Conversation::new())
        .await
        .unwrap();
    assert!(!replaced);
    let context = User::for_test(store.clone(), "alice")
        .context(session.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        context.conversation.entries().last().unwrap().content(),
        "one more"
    );
}

#[tokio::test]
async fn compaction_waits_until_the_memory_keeper_read_the_turns() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let chat = long_chat();
    let session = save_chat(&store, "unread", &chat, 150_000).await;
    let model: Model = "openai:test".parse().unwrap();
    // The keeper has read only up to the first turn: the next ones would be summarized unread.
    let first_reply = chat.entries()[2].timestamp;
    store
        .advance_memory_watermark(&session, first_reply)
        .await
        .unwrap();

    assert!(
        !compact(&store, &SummaryStub, &model, &session, 102_400)
            .await
            .unwrap()
    );
    let kept = store.session_context(&session).await.unwrap().unwrap();
    assert!(
        !kept
            .conversation
            .entries()
            .iter()
            .any(|entry| entry.is_summary())
    );

    // Once it has read everything, compaction goes ahead.
    let last = chat.entries().last().unwrap().timestamp;
    store
        .advance_memory_watermark(&session, last + chrono::Duration::milliseconds(1))
        .await
        .unwrap();
    assert!(
        compact(&store, &SummaryStub, &model, &session, 102_400)
            .await
            .unwrap()
    );
}

fn default_floor() -> SweepFloor {
    SweepFloor {
        window: DEFAULT_WINDOW,
        reply_room: reply_room(DEFAULT_WINDOW),
    }
}

fn settings(enabled: bool, percent: u8, cap_tokens: u32) -> CompactionSettings {
    CompactionSettings {
        enabled,
        percent,
        cap_tokens,
    }
}

#[test]
fn compact_at_follows_the_users_settings() {
    // The defaults: 80% of the window, at most 250k.
    assert_eq!(compact_at(Some(1_000_000), &DEFAULTS), Some(250_000));
    assert_eq!(compact_at(Some(200_000), &DEFAULTS), Some(160_000));
    assert_eq!(compact_at(None, &DEFAULTS), Some(102_400));
    // A lower share and cap.
    assert_eq!(
        compact_at(Some(200_000), &settings(true, 50, 250_000)),
        Some(100_000)
    );
    assert_eq!(
        compact_at(Some(1_000_000), &settings(true, 95, 600_000)),
        Some(600_000)
    );
    // Never past the room the agent keeps for the reply.
    assert_eq!(
        compact_at(Some(128_000), &settings(true, 95, 250_000)),
        Some(111_616)
    );
    // A typed 100% still keeps room for the reply; a small typed cap wins.
    assert_eq!(
        compact_at(Some(200_000), &settings(true, 100, 10_000_000)),
        Some(183_616)
    );
    assert_eq!(
        compact_at(Some(200_000), &settings(true, 37, 8_000)),
        Some(8_000)
    );
    // Off.
    assert_eq!(
        compact_at(Some(200_000), &settings(false, 80, 250_000)),
        None
    );
    assert!(matches!(
        agent_rule(Some(200_000), &settings(false, 80, 250_000)),
        CompactionOverride::Off
    ));
    assert!(matches!(
        agent_rule(Some(200_000), &DEFAULTS),
        CompactionOverride::Tokens(160_000)
    ));
}

#[tokio::test]
async fn the_sweep_follows_each_users_settings() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");

    let medium = save(&store, "medium", 80_000).await;
    make_idle(&store, medium.id).await;
    // 80k is under the default 102k on a 128k window.
    let picked = store
        .sessions_to_compact(default_floor(), IDLE_BEFORE_COMPACT)
        .await
        .unwrap();
    assert!(picked.is_empty());

    // At 50% it is over the 64k limit.
    let half = settings(true, 50, 250_000);
    store.set_compaction_settings(&alice, &half).await.unwrap();
    assert_eq!(store.compaction_settings("alice").await.unwrap(), half);
    let picked = store
        .sessions_to_compact(default_floor(), IDLE_BEFORE_COMPACT)
        .await
        .unwrap();
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].settings, half);

    // Off: never picked.
    store
        .set_compaction_settings(&alice, &settings(false, 50, 250_000))
        .await
        .unwrap();
    let picked = store
        .sessions_to_compact(default_floor(), IDLE_BEFORE_COMPACT)
        .await
        .unwrap();
    assert!(picked.is_empty());
    // A user the server does not know gets the defaults.
    assert_eq!(store.compaction_settings("nobody").await.unwrap(), DEFAULTS);
}
