//! Routines: opening one gives its one dedicated chat, to its owner only.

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
