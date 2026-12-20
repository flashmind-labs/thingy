use super::*;
use crate::account::user::{User, UserKey};
use crate::store::{TestDb, test_chat, test_turn};
use flashmind::types::ReasoningLevel;
use uuid::Uuid;

async fn chat(store: &Store, name: &str) -> SessionRef {
    let session = test_chat(name);
    test_turn(store, &UserKey::for_test("alice"), session, "hi", 1000)
        .await
        .unwrap();
    SessionRef {
        user: "alice".into(),
        id: session,
    }
}

async fn set_updated(store: &Store, session: Uuid, ago: &str) {
    sqlx::query("UPDATE chats SET updated_at = now() - $1::interval WHERE id = $2")
        .bind(ago)
        .bind(session)
        .execute(store.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn picks_quiet_changed_sessions_and_keeps_manual_titles() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let quiet = chat(&store, "quiet").await;
    let busy = chat(&store, "busy").await;
    let renamed = chat(&store, "renamed").await;
    let old = chat(&store, "old").await;
    set_updated(&store, quiet.id, "5 minutes").await;
    set_updated(&store, renamed.id, "5 minutes").await;
    set_updated(&store, old.id, "2 days").await;
    assert!(
        User::for_test(store.clone(), "alice")
            .rename_session(renamed.id, "Mine")
            .await
            .unwrap()
    );

    let picked = store.sessions_to_title(IDLE_BEFORE_RETITLE).await.unwrap();
    assert_eq!(picked, vec![quiet.clone()]);

    // A title written after the last change is current until the next one.
    sqlx::query("UPDATE chats SET title = 'Greeting', titled_at = now() WHERE id = $1")
        .bind(quiet.id)
        .execute(store.pool())
        .await
        .unwrap();
    assert!(
        store
            .sessions_to_title(IDLE_BEFORE_RETITLE)
            .await
            .unwrap()
            .is_empty()
    );

    assert!(
        !store
            .set_generated_title(&renamed, "Generated")
            .await
            .unwrap()
    );
    assert!(store.set_generated_title(&busy, "Busy one").await.unwrap());
    let titles: Vec<(String, String)> = User::for_test(store.clone(), "alice")
        .sessions()
        .await
        .unwrap()
        .into_iter()
        .map(|s| (s.id, s.title))
        .collect();
    assert!(titles.contains(&(renamed.id.to_string(), "Mine".into())));
    assert!(titles.contains(&(busy.id.to_string(), "Busy one".into())));
    assert!(titles.contains(&(quiet.id.to_string(), "Greeting".into())));
    assert!(titles.contains(&(old.id.to_string(), "hi".into())));
}

#[tokio::test]
async fn deletes_sessions_in_bulk() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();

    for id in ["a", "b", "c"] {
        chat(&store, id).await;
    }

    let deleted = User::for_test(store.clone(), "alice")
        .delete_sessions(&[test_chat("a"), test_chat("c"), test_chat("missing")])
        .await
        .unwrap();
    assert_eq!(deleted, 2);
    let left: Vec<String> = User::for_test(store.clone(), "alice")
        .sessions()
        .await
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(left, vec![test_chat("b").to_string()]);
}

#[test]
fn counts_words_in_any_script_and_leaves_out_sound_tags() {
    assert_eq!(words("hi"), 1);
    assert_eq!(words("سلام"), 1);
    assert_eq!(words("Привет!"), 1);
    assert_eq!(words("Hello there"), 2);
    assert_eq!(words("Book a table for two tonight"), 6);
    assert_eq!(words("Забронируй столик на вечер"), 4);
    assert_eq!(words("(music) [silence] ..."), 0);
    assert_eq!(words("你好"), 1);
    assert_eq!(words("帮我订明天的机票"), 4);
}

/// Fails the test if the titles ask a model.
struct NoModel;

#[async_trait::async_trait]
impl flashmind::types::LlmProvider for NoModel {
    fn name(&self) -> &str {
        "none"
    }
    fn provider(&self) -> flashmind::types::Provider {
        flashmind::types::Provider::OpenAi
    }
    fn complete(
        &self,
        _request: flashmind::types::CompletionRequest,
    ) -> flashmind::types::CompletionStream {
        unreachable!("a greeting is titled without a model")
    }
}

#[tokio::test]
async fn a_greeting_keeps_the_users_words_as_its_title() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let llm = AgentLlmConfig::new("openai:test".parse().expect("a model name"));
    let generator = Generator {
        provider: &NoModel,
        llm: &llm,
        user: "alice",
        reasoning: ReasoningLevel::Low,
    };
    // `chat` holds only "hi", so the idle retitle leaves it too.
    let greeted = chat(&store, "greeted").await;

    assert!(!name_first(&store, generator, &greeted, "Привет!").await);
    assert!(!retitle(&store, generator, &greeted).await.unwrap());
    let titles: Vec<(String, String)> = User::for_test(store.clone(), "alice")
        .sessions()
        .await
        .unwrap()
        .into_iter()
        .map(|s| (s.id, s.title))
        .collect();
    assert_eq!(titles, vec![(greeted.id.to_string(), "hi".into())]);
}
