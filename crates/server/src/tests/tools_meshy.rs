//! flashmind's Meshy tools in a chat, over a fake Meshy: nothing here asks the real one.

use super::*;
use crate::{
    account::user::UserKey,
    store::{TestDb, test_chat, test_turn},
};
use axum::{
    Json, Router,
    extract::{Path as UrlPath, State},
    http::StatusCode,
    routing::{get, post},
};
use flashmind::llm::three_d::ThreeDProvider;
use std::sync::Mutex;

/// What the fake Meshy was asked, and how it answers.
#[derive(Default)]
struct Fake {
    started: Mutex<Vec<(String, Value)>>,
    deleted: Mutex<usize>,
    balance: Option<u64>,
    /// The state every task stays in.
    status: &'static str,
    refuses: Option<StatusCode>,
}

async fn serve(fake: Arc<Fake>) -> ThreeDClient {
    let refused = |status: StatusCode| (status, Json(json!({ "message": "Meshy's own words." })));
    let app = Router::new()
        .route(
            "/openapi/v2/balance",
            get(move |State(fake): State<Arc<Fake>>| async move {
                match (fake.refuses, fake.balance) {
                    (Some(status), _) => refused(status),
                    (None, Some(left)) => (StatusCode::OK, Json(json!({ "balance": left }))),
                    (None, None) => refused(StatusCode::SERVICE_UNAVAILABLE),
                }
            }),
        )
        .route(
            "/openapi/v2/tasks/{id}",
            get(|State(fake): State<Arc<Fake>>| async move {
                Json(json!({ "status": fake.status, "output": null }))
            })
            .delete(|State(fake): State<Arc<Fake>>| async move {
                *fake.deleted.lock().unwrap() += 1;
            }),
        )
        .route(
            "/openapi/v2/{endpoint}",
            post(
                move |State(fake): State<Arc<Fake>>,
                      UrlPath(endpoint): UrlPath<String>,
                      Json(body): Json<Value>| async move {
                    if let Some(status) = fake.refuses {
                        return refused(status);
                    }

                    fake.started.lock().unwrap().push((endpoint, body));
                    (StatusCode::ACCEPTED, Json(json!({ "id": "task-1" })))
                },
            ),
        )
        .with_state(fake);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    ThreeDClient::new(ThreeDProvider::Meshy, "test-key")
        .unwrap()
        .with_base_url(url.parse().unwrap())
}

struct Setup {
    _db: TestDb,
    user: Arc<User>,
    chat: Uuid,
    _fake: Arc<Fake>,
    client: ThreeDClient,
    sent: SentPictures,
    stop: CancellationToken,
}

impl Setup {
    async fn new(fake: Fake) -> Self {
        let db = TestDb::new().await.unwrap();
        let store = db.store().await.unwrap();
        let chat = test_chat("meshy");
        test_turn(&store, &UserKey::for_test("alice"), chat, "hi", 1000)
            .await
            .unwrap();
        let fake = Arc::new(fake);
        Self {
            user: User::for_test(store, "alice"),
            _db: db,
            chat,
            client: serve(fake.clone()).await,
            _fake: fake,
            sent: SentPictures::default(),
            stop: CancellationToken::new(),
        }
    }

    fn shared(&self, approved: Approved) -> Meshy {
        Meshy {
            user: self.user.clone(),
            chat: self.chat,
            sent: self.sent.clone(),
            client: self.client.clone(),
            approved,
            owner: true,
            stop: self.stop.clone(),
        }
    }

    fn tools(&self, approved: Approved) -> ToolRegistry {
        let mut registry = ToolRegistry::new();
        register(&mut registry, self.shared(approved)).unwrap();
        registry
    }
}

/// An account with credits, whose tasks fail as soon as they are asked about.
fn rich() -> Fake {
    Fake {
        balance: Some(412),
        status: "FAILED",
        ..Default::default()
    }
}

#[tokio::test]
async fn every_tool_that_can_cost_credits_asks_first() {
    let setup = Setup::new(rich()).await;
    let tools = setup.tools(Approved::default());
    let mut free = Vec::new();

    for name in tools.list() {
        if !pays(name) {
            assert_eq!(credits(name, &json!({})), Some(0), "{name}");
            free.push(name);
        }
    }

    free.sort();
    assert_eq!(free, ["animation_library_3d", "fetch_3d", "meshy_account"]);
    assert_eq!(tools.list().len(), PAID.len() + free.len());
}
