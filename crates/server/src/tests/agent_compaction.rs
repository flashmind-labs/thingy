use super::*;
use crate::account::user::{User, UserKey};
use crate::agent::models::ModelChoices;
use crate::app::{App, Draws, Message, ServerTools};
use crate::protocol::DeviceKind;
use crate::store::{CreateRun, FinishedTurn, RunStatus, TestDb, test_chat, test_steps};
use async_trait::async_trait;
use flashmind::{
    core::{Conversation, ConversationEntry},
    types::{
        AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, Provider, StreamEvent,
    },
};
use std::sync::Arc;
use uuid::Uuid;

/// Answers every call with a summary, keeping what each was asked.
#[derive(Default)]
struct SummaryStub {
    asked: std::sync::Mutex<Vec<String>>,
}

#[async_trait]
impl LlmProvider for SummaryStub {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let messages: Vec<_> = request
            .messages
            .iter()
            .map(|message| message.content.as_str())
            .collect();
        self.asked.lock().unwrap().push(messages.join("\n"));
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

async fn app(store: &Store) -> (Arc<App>, Arc<User>) {
    app_on(store, Arc::new(SummaryStub::default())).await
}

async fn app_on(store: &Store, provider: Arc<SummaryStub>) -> (Arc<App>, Arc<User>) {
    let model: Model = "openai:test".parse().unwrap();
    let choices = ModelChoices::resolve(provider.as_ref(), model.clone(), Vec::new()).await;
    let app = App::new(
        store.clone(),
        provider,
        AgentLlmConfig::new(model),
        ServerTools::default(),
        choices,
    );
    (app, User::for_test(store.clone(), "alice"))
}

async fn compacted(store: &Store, session: &SessionRef) -> bool {
    let context = store.session_context(session).await.unwrap().unwrap();
    context
        .conversation
        .entries()
        .iter()
        .any(|entry| entry.is_summary())
}

#[tokio::test]
async fn compacts_a_chat_over_its_limit_and_keeps_the_messages() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let model: Model = "openai:test".parse().unwrap();
    let (app, user) = app(&store).await;
    let long = save(&store, "long", 150_000).await;
    let short = save(&store, "short", 50_000).await;

    assert!(app.compact_if_over(&user, long.id, &model).await);
    assert!(!app.compact_if_over(&user, short.id, &model).await);

    let context = store.session_context(&long).await.unwrap().unwrap();
    let entries = context.conversation.entries();
    assert!(entries.iter().any(|entry| entry.is_summary()));
    // The two newest turns are kept verbatim after the summary.
    assert_eq!(entries.last().unwrap().content(), "reply 3");
    assert!(!compacted(&store, &short).await);

    // The apps still get every message.
    let messages = store.chat_messages(long.id).await.unwrap();
    assert_eq!(messages.len(), test_steps(&long_chat()).len());
    // Compacting resets the token count, so it is not done twice.
    assert!(!app.compact_if_over(&user, long.id, &model).await);
}

#[tokio::test]
async fn the_memory_keeper_reads_skipped_turns_before_they_are_compacted() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let model: Model = "openai:test".parse().unwrap();
    let (app, user) = app(&store).await;
    let chat = long_chat();
    let session = save_chat(&store, "skipped", &chat, 150_000).await;
    let read_to = chat.entries()[2].timestamp;
    store
        .advance_memory_watermark(&session, read_to)
        .await
        .unwrap();

    assert!(app.compact_if_over(&user, session.id, &model).await);
    assert!(compacted(&store, &session).await);
    let watermark = store.memory_watermark(&session).await.unwrap().unwrap();
    assert!(watermark > chat.entries().last().unwrap().timestamp);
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
        !compact(&store, &SummaryStub::default(), &model, &session, 102_400)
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
        compact(&store, &SummaryStub::default(), &model, &session, 102_400)
            .await
            .unwrap()
    );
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
async fn compaction_follows_each_users_settings() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let model: Model = "openai:test".parse().unwrap();
    let (app, user) = app(&store).await;
    let alice = UserKey::for_test("alice");
    let medium = save(&store, "medium", 80_000).await;

    // 80k is under the default 102k on a 128k window.
    assert!(!app.compact_if_over(&user, medium.id, &model).await);

    // Off: not even over the limit.
    store
        .set_compaction_settings(&alice, &settings(false, 50, 250_000))
        .await
        .unwrap();
    assert!(!app.compact_if_over(&user, medium.id, &model).await);

    // At 50% it is over the 64k limit.
    let half = settings(true, 50, 250_000);
    store.set_compaction_settings(&alice, &half).await.unwrap();
    assert_eq!(store.compaction_settings("alice").await.unwrap(), half);
    assert!(app.compact_if_over(&user, medium.id, &model).await);
    // A user the server does not know gets the defaults.
    assert_eq!(store.compaction_settings("nobody").await.unwrap(), DEFAULTS);
}

#[tokio::test]
async fn a_turn_on_a_chat_over_its_limit_is_asked_with_the_summary() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let provider = Arc::new(SummaryStub::default());
    let (app, user) = app_on(&store, provider.clone()).await;
    let long = save(&store, "long", 150_000).await;

    let message = Message {
        session_id: long.id,
        request_id: Uuid::new_v4(),
        message: "What next?".into(),
        bot_id: None,
        cron_id: None,
        scheduled: None,
        always_sent: false,
        forget_prior: false,
        woken: None,
        images: Vec::new(),
        files: Vec::new(),
        voice: None,
        spoken: false,
        screen: None,
        answer: None,
        model: None,
        thinking: None,
        origin: DeviceKind::Desktop {},
        platform: None,
        draws: Draws::default(),
        handed: None,
        resumed: false,
        untrusted: false,
    };
    let CreateRun::Created(run) = app.submit(&user, message).await.unwrap() else {
        panic!("the run was not created");
    };
    let live = app.live(&run.id).await.unwrap();
    live.done.cancelled().await;

    let asked = provider.asked.lock().unwrap().clone();
    let turn = asked
        .iter()
        .find(|prompt| prompt.contains("What next?") && !prompt.contains("turn 0 "))
        .expect("the turn was asked without the old history");
    assert!(turn.contains("Plan a trip."), "{turn}");
}
