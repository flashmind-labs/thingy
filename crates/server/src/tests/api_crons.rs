//! Routines: a suggested name is made from the task and saved only by a rename.

use super::*;
use crate::{
    account::user::User,
    agent::models::ModelChoices,
    app::{App, ServerTools},
    store::TestDb,
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider,
    StreamEvent,
};
use iroh::SecretKey;
use std::sync::Arc;

/// A model that names everything the same.
struct Answer(&'static str);

#[async_trait]
impl LlmProvider for Answer {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        let answer = self.0.to_owned();
        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta(answer));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

fn cx(app: &Arc<App>, user: &str) -> Cx {
    Cx {
        app: app.clone(),
        user: User::for_test(app.store.clone(), user),
        device: DeviceKind::Desktop {},
        primary: true,
        key: SecretKey::generate().public(),
        server: SecretKey::generate().public(),
        platform: None,
    }
}

async fn app(model: &'static str) -> (TestDb, Arc<App>) {
    let db = TestDb::new().await.unwrap();
    let app = App::new(
        db.store().await.unwrap(),
        Arc::new(Answer(model)),
        AgentLlmConfig::new("openai:test".parse().unwrap()),
        ServerTools::default(),
        ModelChoices::only("openai:test".parse().unwrap()),
    );
    (db, app)
}

async fn label(cx: &Cx, id: &str) -> String {
    let crons = list_crons(cx.clone(), ListCrons {}).await.unwrap();
    crons.into_iter().find(|c| c.id == id).unwrap().label
}

#[tokio::test]
async fn a_suggested_name_comes_from_the_task_and_is_saved_only_by_a_rename() {
    let (_db, app) = app("\"Plant watering.\"").await;
    let alice = cx(&app, "alice");
    let bob = cx(&app, "bob");
    let id = create_cron(
        alice.clone(),
        CreateCron {
            label: "Mine".into(),
            prompt: "Remind me to water the plants".into(),
            schedule: "0 9 * * *".into(),
            bot_id: None,
        },
    )
    .await
    .unwrap();

    let name = suggest_cron_name(alice.clone(), SuggestCronName { id: id.clone() })
        .await
        .unwrap();
    assert_eq!(name, "Plant watering");
    assert_eq!(label(&alice, &id).await, "Mine");

    // Someone else's routine, or none, is not found.
    let theirs = suggest_cron_name(bob, SuggestCronName { id: id.clone() }).await;
    assert!(matches!(theirs, Err(ApiError::NotFound {})));
    let none = suggest_cron_name(alice.clone(), SuggestCronName { id: "nope".into() }).await;
    assert!(matches!(none, Err(ApiError::NotFound {})));

    update_cron(
        alice.clone(),
        UpdateCron {
            id: id.clone(),
            enabled: None,
            label: Some(name),
            schedule: None,
            bot_id: None,
            clear_bot: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(label(&alice, &id).await, "Plant watering");
}

#[tokio::test]
async fn a_name_the_model_cannot_make_is_a_conflict() {
    let (_db, app) = app("  \n").await;
    let alice = cx(&app, "alice");
    let id = create_cron(
        alice.clone(),
        CreateCron {
            label: "Mine".into(),
            prompt: "Remind me to water the plants".into(),
            schedule: "0 9 * * *".into(),
            bot_id: None,
        },
    )
    .await
    .unwrap();

    let suggested = suggest_cron_name(alice.clone(), SuggestCronName { id: id.clone() }).await;
    assert!(matches!(suggested, Err(ApiError::Conflict { .. })));
    assert_eq!(label(&alice, &id).await, "Mine");
}

#[tokio::test]
async fn open_cron_chat_returns_one_dedicated_chat_per_routine() {
    let (_db, app) = app("Plants").await;
    let alice = cx(&app, "alice");
    let bob = cx(&app, "bob");
    let id = create_cron(
        alice.clone(),
        CreateCron {
            label: "Evening digest".into(),
            prompt: "Summarize unread mail".into(),
            schedule: "0 18 * * *".into(),
            bot_id: None,
        },
    )
    .await
    .unwrap();

    let crons = list_crons(alice.clone(), ListCrons {}).await.unwrap();
    let expected_chat = crons[0].chat_id.clone().expect("routine has a chat_id");

    let opened = open_cron_chat(alice.clone(), OpenCronChat { id: id.clone() })
        .await
        .unwrap();
    assert_eq!(opened, expected_chat);

    // The opened chat exists immediately with the routine's title and empty history.
    let chat_uuid: uuid::Uuid = opened.parse().unwrap();
    let history = alice.user.session_messages(chat_uuid).await.unwrap();
    assert_eq!(history, Some(Vec::new()));
    let sessions = alice.user.sessions().await.unwrap();
    let session = sessions
        .iter()
        .find(|s| s.id == opened)
        .expect("session listed");
    assert_eq!(session.title, "Evening digest");

    // Reopening returns the same chat; another user or unknown id gets NotFound.
    let again = open_cron_chat(alice.clone(), OpenCronChat { id: id.clone() })
        .await
        .unwrap();
    assert_eq!(again, opened);
    assert!(matches!(
        open_cron_chat(bob, OpenCronChat { id: id.clone() }).await,
        Err(ApiError::NotFound {})
    ));
    assert!(matches!(
        open_cron_chat(
            alice.clone(),
            OpenCronChat {
                id: "missing".into()
            }
        )
        .await,
        Err(ApiError::NotFound {})
    ));

    // Deleting the chat and opening the routine again recreates the same dedicated chat.
    assert!(alice.user.delete_session(chat_uuid).await.unwrap());
    let recreated = open_cron_chat(alice.clone(), OpenCronChat { id })
        .await
        .unwrap();
    assert_eq!(recreated, opened);
    assert_eq!(
        alice.user.session_messages(chat_uuid).await.unwrap(),
        Some(Vec::new())
    );
}
