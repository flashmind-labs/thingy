use super::*;
use crate::account::user::{User, UserKey};
use crate::store::RoutineName;
use crate::store::{TestDb, test_chat, test_turn};
use flashmind::types::ReasoningLevel;
use serde_json::json;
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
    let recent = chat(&store, "recent").await;
    set_updated(&store, quiet.id, "15 minutes").await;
    // Changed 5 minutes ago: not quiet for long enough yet.
    set_updated(&store, recent.id, "5 minutes").await;
    set_updated(&store, renamed.id, "15 minutes").await;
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
            .set_generated_title(&renamed, "Generated", TitleSource::Provisional)
            .await
            .unwrap()
    );
    assert!(
        store
            .set_generated_title(&busy, "Busy one", TitleSource::Provisional)
            .await
            .unwrap()
    );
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

/// The title `session` is listed with.
async fn title(store: &Store, session: &SessionRef) -> String {
    User::for_test(store.clone(), "alice")
        .sessions()
        .await
        .unwrap()
        .into_iter()
        .find(|s| s.id == session.id.to_string())
        .map(|s| s.title)
        .unwrap()
}

/// Saves a routine of alice's named `label`, as the Routines list does.
async fn routine(store: &Store, label: &str) -> Uuid {
    let id = store
        .create_cron(
            &UserKey::for_test("alice"),
            label,
            "0 9 * * *",
            "Water the plants",
        )
        .await
        .unwrap();
    id.parse().unwrap()
}

#[tokio::test]
async fn a_routines_chat_is_named_after_it_and_not_retitled() {
    use crate::store::RoutineTitle;

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let own = chat(&store, "own").await;
    let plants = routine(&store, "Plants").await;
    let digest = routine(&store, "Morning digest").await;

    assert!(
        store
            .title_from_routine(&own, plants, RoutineTitle::IfUnnamed)
            .await
            .unwrap()
    );
    assert_eq!(title(&store, &own).await, "Plants");

    // Another routine replying in it leaves the name it has.
    assert!(
        !store
            .title_from_routine(&own, digest, RoutineTitle::IfUnnamed)
            .await
            .unwrap()
    );
    assert_eq!(title(&store, &own).await, "Plants");

    // Neither the idle retitle nor a first title replaces it.
    set_updated(&store, own.id, "15 minutes").await;
    assert!(
        !store
            .sessions_to_title(IDLE_BEFORE_RETITLE)
            .await
            .unwrap()
            .contains(&own)
    );
    assert!(
        !store
            .set_generated_title(&own, "Watering", TitleSource::Provisional)
            .await
            .unwrap()
    );
    assert_eq!(title(&store, &own).await, "Plants");

    // An existing titled chat keeps its title when a routine runs inside it.
    let existing = chat(&store, "existing").await;
    assert!(
        store
            .set_generated_title(&existing, "Upload progress", TitleSource::Provisional)
            .await
            .unwrap()
    );
    assert!(
        !store
            .title_from_routine(&existing, plants, RoutineTitle::IfUnnamed)
            .await
            .unwrap()
    );
    assert_eq!(title(&store, &existing).await, "Upload progress");
}

#[tokio::test]
async fn a_routines_dedicated_chat_takes_its_name_and_follows_renames() {
    use crate::routines::cron::ThingyCronStore;
    use flashmind::cron::{CronRegistry, JobSchedule};
    use std::sync::Arc;

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let registry = CronRegistry::new(Arc::new(ThingyCronStore::for_user(store.clone(), "alice")));
    let metadata = json!({"user_id": "alice"});

    // The assistant names no routine: it is named from its task, and gets its own chat.
    let first = registry
        .create_with_metadata(
            JobSchedule::Cron("0 9 * * *".to_owned()),
            "Water the plants on the balcony and the kitchen window sill\nThen tell me".to_owned(),
            false,
            metadata.clone(),
        )
        .await
        .unwrap();
    let second = registry
        .create_with_metadata(
            JobSchedule::Cron("0 18 * * 5".to_owned()),
            "Remind me to call mum".to_owned(),
            false,
            metadata,
        )
        .await
        .unwrap();

    let first_chat = SessionRef {
        user: "alice".into(),
        id: store
            .open_cron_chat(&alice, &first.id.to_string())
            .await
            .unwrap()
            .unwrap(),
    };
    let second_chat = SessionRef {
        user: "alice".into(),
        id: store
            .open_cron_chat(&alice, &second.id.to_string())
            .await
            .unwrap()
            .unwrap(),
    };
    assert_ne!(first_chat.id, second_chat.id);
    assert_eq!(
        title(&store, &first_chat).await,
        "Water the plants on the balcony and the"
    );
    assert_eq!(title(&store, &second_chat).await, "Remind me to call mum");

    // Renamed in the Routines list, only that routine's chat follows.
    assert!(
        store
            .update_cron(&alice, &first.id.to_string(), None, Some("Plants"), None)
            .await
            .unwrap()
    );
    assert_eq!(title(&store, &first_chat).await, "Plants");
    assert_eq!(title(&store, &second_chat).await, "Remind me to call mum");

    // Its chat stays named after it from the idle retitle.
    set_updated(&store, first_chat.id, "15 minutes").await;
    assert!(
        !store
            .sessions_to_title(IDLE_BEFORE_RETITLE)
            .await
            .unwrap()
            .contains(&first_chat)
    );
}

#[tokio::test]
async fn a_typed_title_wins_over_a_routine() {
    use crate::store::RoutineTitle;

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let named = chat(&store, "named").await;
    let plants = routine(&store, "Plants").await;
    assert!(
        store
            .title_from_routine(&named, plants, RoutineTitle::Always)
            .await
            .unwrap()
    );

    assert!(
        User::for_test(store.clone(), "alice")
            .rename_session(named.id, "Garden")
            .await
            .unwrap()
    );
    assert!(
        store
            .update_cron(&alice, &plants.to_string(), None, Some("Balcony"), None)
            .await
            .unwrap()
    );
    assert_eq!(title(&store, &named).await, "Garden");
    assert!(
        !store
            .title_from_routine(&named, plants, RoutineTitle::Always)
            .await
            .unwrap()
    );
    assert_eq!(title(&store, &named).await, "Garden");
}

/// A model that names everything `name`, or fails when `name` is `None`.
struct Names(Option<&'static str>);

#[async_trait::async_trait]
impl flashmind::types::LlmProvider for Names {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> flashmind::types::Provider {
        flashmind::types::Provider::OpenAi
    }
    fn complete(
        &self,
        _request: flashmind::types::CompletionRequest,
    ) -> flashmind::types::CompletionStream {
        use flashmind::types::{FinishReason, StreamEvent};

        let name = self.0;
        Box::pin(async_stream::stream! {
            match name {
                Some(name) => {
                    yield Ok(StreamEvent::ContentDelta(name.to_owned()));
                    yield Ok(StreamEvent::Finished(FinishReason::Stop));
                }
                None => yield Err(anyhow::anyhow!("the model is down")),
            }
        })
    }
}

#[tokio::test]
async fn a_title_from_the_whole_chat_stays_when_the_chat_goes_on() {
    use crate::store::TurnsToDelete;

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let llm = AgentLlmConfig::new("openai:test".parse().expect("a model name"));
    let trip = SessionRef {
        user: "alice".into(),
        id: test_chat("trip"),
    };
    let say = async |text: &str, at: i64| {
        test_turn(&store, &alice, trip.id, text, at).await.unwrap();
        // Titled before this message, which is now 15 minutes old.
        sqlx::query("UPDATE chats SET titled_at = now() - interval '1 hour' WHERE id = $1")
            .bind(trip.id)
            .execute(store.pool())
            .await
            .unwrap();
        set_updated(&store, trip.id, "15 minutes").await;
    };

    // A title from the first message gives way to one from the whole chat.
    say("Plan a trip to Lisbon", 1000).await;
    store
        .set_generated_title(&trip, "Lisbon", TitleSource::Provisional)
        .await
        .unwrap();
    say("Hotels near the river too", 2000).await;
    assert_eq!(
        retitle_idle(&store, &Names(Some("Lisbon trip plan")), &llm).await,
        vec![trip.clone()]
    );
    assert_eq!(title(&store, &trip).await, "Lisbon trip plan");

    // That one stays, whatever is said next.
    say("Now compare airline miles", 3000).await;
    assert!(
        retitle_idle(&store, &Names(Some("Airline miles")), &llm)
            .await
            .is_empty()
    );
    assert_eq!(title(&store, &trip).await, "Lisbon trip plan");

    // Rewritten from its first message, the chat is titled again.
    store
        .delete_turn(&alice, trip.id, 1000, TurnsToDelete::Onward)
        .await
        .unwrap();
    say("Write a birthday poem for mum", 4000).await;
    assert_eq!(
        retitle_idle(&store, &Names(Some("Birthday poem")), &llm).await,
        vec![trip.clone()]
    );
    assert_eq!(title(&store, &trip).await, "Birthday poem");
}

/// Runs the routine naming sweep on a model that answers `name`.
async fn name_routines(store: &Store, name: Option<&'static str>) -> usize {
    let llm = AgentLlmConfig::new("openai:test".parse().expect("a model name"));
    name_pending_routines(store, &Names(name), &llm).await
}

/// The label alice's routine `id` is listed with.
async fn routine_label(store: &Store, id: Uuid) -> String {
    store
        .list_crons(&UserKey::for_test("alice"))
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.id == id.to_string())
        .map(|c| c.label)
        .unwrap()
}

async fn routine_source(store: &Store, id: Uuid) -> String {
    sqlx::query_scalar("SELECT label_source FROM crons WHERE id = $1")
        .bind(id.to_string())
        .fetch_one(store.pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn a_routine_the_assistant_sets_up_is_named_by_the_model_and_its_chat_follows() {
    use crate::routines::cron::ThingyCronStore;
    use flashmind::cron::{CronRegistry, JobSchedule};
    use std::sync::Arc;

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let registry = CronRegistry::new(Arc::new(ThingyCronStore::for_user(store.clone(), "alice")));
    let job = registry
        .create_with_metadata(
            JobSchedule::Cron("0 9 * * *".to_owned()),
            "Water the plants on the balcony and the kitchen window sill".to_owned(),
            false,
            json!({"user_id": "alice"}),
        )
        .await
        .unwrap();
    let own = SessionRef {
        user: "alice".into(),
        id: store
            .open_cron_chat(&alice, &job.id.to_string())
            .await
            .unwrap()
            .unwrap(),
    };
    let cut = "Water the plants on the balcony and the";
    assert_eq!(routine_label(&store, job.id).await, cut);
    assert_eq!(title(&store, &own).await, cut);

    assert_eq!(name_routines(&store, Some("**Balcony plants.**")).await, 1);
    assert_eq!(routine_label(&store, job.id).await, "Balcony plants");
    assert_eq!(routine_source(&store, job.id).await, "generated");
    assert_eq!(title(&store, &own).await, "Balcony plants");

    // Named once: a run or a pause keeps the name and asks no model.
    let mut paused = registry.get(job.id).await.unwrap().unwrap();
    paused.enabled = false;
    registry.update(&paused).await.unwrap();
    assert_eq!(routine_label(&store, job.id).await, "Balcony plants");
    assert_eq!(name_routines(&store, None).await, 0);

    // A new task is named again; the old name stays until then.
    let mut changed = registry.get(job.id).await.unwrap().unwrap();
    changed.task = "Remind me to call mum".to_owned();
    registry.update(&changed).await.unwrap();
    assert_eq!(routine_label(&store, job.id).await, "Balcony plants");
    assert_eq!(name_routines(&store, Some("Call mum")).await, 1);
    assert_eq!(routine_label(&store, job.id).await, "Call mum");
    assert_eq!(title(&store, &own).await, "Call mum");
}

#[tokio::test]
async fn a_failed_naming_falls_back_to_the_task_and_is_tried_again_later() {
    use crate::routines::cron::ThingyCronStore;
    use flashmind::cron::{CronRegistry, JobSchedule};
    use std::sync::Arc;

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let registry = CronRegistry::new(Arc::new(ThingyCronStore::for_user(store.clone(), "alice")));
    let job = registry
        .create_with_metadata(
            JobSchedule::Cron("0 9 * * *".to_owned()),
            "Water the plants".to_owned(),
            false,
            json!({"user_id": "alice"}),
        )
        .await
        .unwrap();
    // Named before, then its task changed: the old name is wrong now.
    sqlx::query("UPDATE crons SET label = 'Old name' WHERE id = $1")
        .bind(job.id.to_string())
        .execute(store.pool())
        .await
        .unwrap();

    assert_eq!(name_routines(&store, None).await, 0);
    assert_eq!(routine_label(&store, job.id).await, "Water the plants");
    assert_eq!(routine_source(&store, job.id).await, "pending");

    // Not tried again straight away, but once the wait is over.
    assert_eq!(name_routines(&store, Some("Plants")).await, 0);
    sqlx::query("UPDATE crons SET label_tried_at = now() - interval '11 minutes' WHERE id = $1")
        .bind(job.id.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    assert_eq!(name_routines(&store, Some("Plants")).await, 1);
    assert_eq!(routine_label(&store, job.id).await, "Plants");
}

#[tokio::test]
async fn a_typed_routine_name_is_never_replaced() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let typed = routine(&store, "Plants").await;
    // The desktop fills in the start of the task when the name is left empty.
    let filled = routine(&store, "Water the plants").await;
    assert_eq!(routine_source(&store, typed).await, "typed");
    assert_eq!(routine_source(&store, filled).await, "pending");

    // Renamed while its naming runs: the rename wins.
    let target = RoutineName {
        user: "alice",
        id: &filled.to_string(),
        prompt: "Water the plants",
    };
    assert!(
        store
            .update_cron(&alice, &filled.to_string(), None, Some("Garden"), None)
            .await
            .unwrap()
    );
    assert!(
        !store
            .set_generated_routine_label(target, "Plant care")
            .await
            .unwrap()
    );
    assert_eq!(routine_label(&store, filled).await, "Garden");
    assert_eq!(name_routines(&store, Some("Plant care")).await, 0);
    assert_eq!(routine_label(&store, typed).await, "Plants");
}

#[tokio::test]
async fn routines_named_from_their_task_before_are_named_at_startup() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let old = routine(&store, "Plants").await;
    // As migration 0127 left a routine 0125 had named from its task.
    sqlx::query("UPDATE crons SET label = 'Reminder', label_source = 'pending' WHERE id = $1")
        .bind(old.to_string())
        .execute(store.pool())
        .await
        .unwrap();

    assert_eq!(name_routines(&store, Some("Plant care")).await, 1);
    assert_eq!(routine_label(&store, old).await, "Plant care");
}
