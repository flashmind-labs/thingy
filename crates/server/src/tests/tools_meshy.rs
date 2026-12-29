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

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAA=";
const GLB_BYTES: &[u8] = b"glTF-fake-model";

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
    fake: Arc<Fake>,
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
            fake,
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

    async fn call(&self, tool: &str, args: Value, approved: bool) -> ToolResult {
        let approved = match approved {
            true => Approved::of(tool, "call-1", args.clone()),
            false => Approved::default(),
        };
        self.call_in(&self.tools(approved), tool, args).await
    }

    async fn call_in(&self, tools: &ToolRegistry, tool: &str, args: Value) -> ToolResult {
        let never = CancellationToken::new();
        let ctx = ToolContext::new("call-1", args, None, &never);
        tools.get(tool).unwrap().execute(ctx).await.unwrap()
    }

    /// What the card of a call shows; nothing is started before it is answered.
    async fn card(&self, tool: &str, args: Value) -> (String, Vec<(String, String)>) {
        let asked = self.call(tool, args, false).await;
        assert!(asked.is_interrupt(), "{}", asked.output());
        assert!(self.fake.started.lock().unwrap().is_empty());
        let payload = asked.payload().unwrap();
        let payload = payload.as_any().downcast_ref::<ApprovalPayload>().unwrap();
        let fields = payload.approval.fields.iter();
        (
            payload.approval.action.clone(),
            fields.map(|f| (f.label.clone(), f.value.clone())).collect(),
        )
    }

    async fn keep(&self, name: &str, mime: &str, data: &[u8]) -> String {
        self.user
            .save_file(self.chat, name, mime, data)
            .await
            .unwrap()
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

/// A tool that makes `files`, as flashmind's do.
struct Makes {
    files: Vec<(&'static str, &'static [u8])>,
    /// The files and arguments it was given.
    given: Mutex<Vec<(Value, Vec<u8>)>>,
}

#[async_trait]
impl Tool for Makes {
    fn name(&self) -> &str {
        "rig_3d"
    }

    fn description(&self) -> &str {
        ""
    }

    fn parameters(&self) -> Value {
        json!({ "type": "object", "properties": {} })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let dir = ctx.working_dir.unwrap();
        let read = match ctx.args["glb"].as_str() {
            Some(path) => std::fs::read(dir.join(path))?,
            None => Vec::new(),
        };
        self.given.lock().unwrap().push((ctx.args.clone(), read));
        let mut saved = Vec::new();

        for (name, data) in &self.files {
            let path = dir.join(name);
            std::fs::write(&path, data)?;
            saved.push(path);
        }

        Ok(
            ToolResult::success(ctx.tool_call_id, "Meshy task t succeeded (5 credits).")
                .with_files(saved),
        )
    }
}

fn output(result: &ToolResult) -> Value {
    assert!(result.is_success(), "{}", result.output());
    serde_json::from_str(&result.output()).unwrap()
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

#[tokio::test]
async fn the_card_says_what_is_sent_and_what_it_costs() {
    let setup = Setup::new(rich()).await;
    let args = json!({ "prompt": "A small castle", "texture": true, "name": "castle" });
    let (action, shown) = setup.card("generate_3d", args).await;
    assert_eq!(action, "make a 3D model with Meshy");
    let shows = |shown: &[(String, String)], label: &str, value: &str| {
        assert!(
            shown.contains(&(label.to_owned(), value.to_owned())),
            "{label}: {value} in {shown:?}"
        );
    };
    shows(&shown, "Prompt", "A small castle");
    shows(&shown, "Texture", "Yes");
    shows(
        &shown,
        "Cost",
        "About 30 of 412 credits, on this server's Meshy account",
    );

    let castle = setup.keep("castle.glb", GLB, GLB_BYTES).await;
    let args = json!({ "glb": { "file_id": castle } });
    let (_, shown) = setup.card("rig_3d", args).await;
    shows(&shown, "Sends", "castle.glb from this chat");

    let silent = Setup::new(Fake::default()).await;
    let args = json!({ "input_task_id": "t", "target_polycount": 5000 });
    let (_, shown) = silent.card("remesh_3d", args).await;
    shows(&shown, "Target polycount", "5000");
    shows(
        &shown,
        "Cost",
        "About 5 credits, on this server's Meshy account",
    );
}

#[tokio::test]
async fn a_call_that_cannot_run_never_shows_a_card() {
    let setup = Setup::new(Fake {
        balance: Some(12),
        ..rich()
    })
    .await;
    let poor = setup.call("generate_3d", json!({ "prompt": "Fox" }), false);
    assert_eq!(
        poor.await.output(),
        "Meshy has 12 credits left and this needs 20. Add credits at meshy.ai."
    );

    let photo = setup.keep("photo.png", "image/png", b"\x89PNG").await;
    let secret = tempfile::NamedTempFile::with_suffix(".glb").unwrap();
    std::fs::write(secret.path(), GLB_BYTES).unwrap();

    for (tool, args) in [
        ("rig_3d", json!({ "glb": { "file_id": photo } })),
        ("rig_3d", json!({ "glb": { "file_id": "nope" } })),
        // Never a path on the server, nor an address.
        ("rig_3d", json!({ "glb": secret.path() })),
        ("rig_3d", json!({ "glb": { "file_id": secret.path() } })),
        ("remesh_3d", json!({ "model_url": "../../etc/passwd" })),
        (
            "remesh_3d",
            json!({ "model_url": "https://example.com/a.glb" }),
        ),
        ("generate_3d", json!({ "images": [secret.path()] })),
        ("generate_3d", json!({ "images": [{ "attached": 1 }] })),
        // What Meshy would refuse after the yes.
        (
            "generate_3d",
            json!({ "prompt": "Fox", "model": "tripo:latest" }),
        ),
        ("remesh_3d", json!({ "input_task_id": "t", "size": 4 })),
        (
            "remesh_3d",
            json!({ "input_task_id": "t", "topology": "hexagon" }),
        ),
        ("creative_lab_3d", json!({ "product": "lamp" })),
    ] {
        let refused = setup.call(tool, args.clone(), false).await;
        assert!(!refused.is_interrupt() && !refused.is_success(), "{args}");
    }
}

#[tokio::test]
async fn an_allowed_call_reaches_meshy_once() {
    let setup = Setup::new(rich()).await;
    setup.sent.sent(&[format!("data:image/png;base64,{PNG}")]);
    let args = json!({ "images": [{ "attached": 1 }], "name": "fox" });
    let tools = setup.tools(Approved::of("generate_3d", "call-1", args.clone()));
    let failed = setup.call_in(&tools, "generate_3d", args.clone()).await;
    assert!(failed.output().contains("refunded"), "{}", failed.output());
    let (endpoint, body) = setup.fake.started.lock().unwrap().remove(0);
    assert_eq!(endpoint, "image-to-3d");
    assert_eq!(body["image_url"], format!("data:image/png;base64,{PNG}"));
    assert!(body.get("name").is_none());

    // One yes pays once.
    assert!(
        setup
            .call_in(&tools, "generate_3d", args)
            .await
            .is_interrupt()
    );
}

#[tokio::test]
async fn a_stop_settles_with_meshy() {
    for (status, says, deleted) in [
        ("PENDING", "so that one was not charged", 1),
        ("IN_PROGRESS", "fetch_3d with task_id task-1", 0),
    ] {
        let setup = Setup::new(Fake { status, ..rich() }).await;
        let stop = async {
            while setup.fake.started.lock().unwrap().is_empty() {
                tokio::task::yield_now().await;
            }
            setup.stop.cancel();
        };
        let call = setup.call("generate_3d", json!({ "prompt": "Fox" }), true);
        let (stopped, ()) = tokio::join!(call, stop);
        assert!(stopped.output().contains(says), "{}", stopped.output());
        assert_eq!(*setup.fake.deleted.lock().unwrap(), deleted);
    }
}

#[tokio::test]
async fn what_it_makes_is_kept_with_the_chat() {
    let setup = Setup::new(rich()).await;
    let castle = setup.keep("castle.glb", GLB, GLB_BYTES).await;
    let png = Box::leak(STANDARD.decode(PNG).unwrap().into_boxed_slice());

    for (files, action, name, more) in [
        (vec![("a.glb", GLB_BYTES)], "send_file", "knight.glb", 0),
        // The model shows; its other formats wait to be sent.
        (
            vec![("a.stl", b"solid".as_slice()), ("a.glb", GLB_BYTES)],
            "send_file",
            "knight-2.glb",
            1,
        ),
        (vec![("a.png", &*png)], "send_image", "knight.png", 0),
    ] {
        let inner = Arc::new(Makes {
            files,
            given: Mutex::default(),
        });
        let args = json!({ "glb": { "file_id": castle }, "name": "knight" });
        let approved = Approved::of("rig_3d", "call-1", args.clone());
        let mut tools = ToolRegistry::new();
        tools.register(Arc::new(MeshyTool {
            inner: inner.clone(),
            shared: Arc::new(setup.shared(approved)),
        }));
        let made = output(&setup.call_in(&tools, "rig_3d", args).await);
        assert_eq!(made["action"], action);
        assert_eq!(made["file"]["name"], name);
        assert_eq!(made["not_shown_yet"].as_array().map_or(0, Vec::len), more);
        assert_eq!(made["result"], "Meshy task t succeeded (5 credits).");
        let id = made["file"]["id"].as_str().unwrap();
        assert!(setup.user.file_part(id, 0, 9).await.unwrap().is_some());

        let (given, read) = inner.given.lock().unwrap().remove(0);
        assert_eq!(given, json!({ "glb": "input-1.glb" }));
        assert_eq!(read, GLB_BYTES);
    }
}
