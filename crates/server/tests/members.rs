//! People the admin invites: their own accounts, what is shared with them, and losing access.

use async_trait::async_trait;
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider,
    ReasoningLevel, Role, SessionId, StreamEvent, TokenUsage,
};
use futures::StreamExt;
use iroh::SecretKey;
use secrecy::SecretString;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use thingy_server::{
    account::credentials::CredentialKey,
    agent::{
        auth::{
            chatgpt::{ChatGptTokens, StoredChatGptAuth},
            grok,
        },
        cache_session::SharedCacheSessions,
        decision::DecisionTool,
        direct::DirectService,
        metering::Metered,
        models::ModelChoices,
        provider::MultiProvider,
        routing::Routed,
    },
    api::http,
    app::{App, ConfigServiceKeys, ProviderAuthRuntime, ServerKeysRuntime, ServerTools},
    browser::BrowserHost,
    memory::memories::embeddings::EmbedderConfig,
    protocol::{
        AddMcpServerWith, ApiError, CancelMemberInvite, Chat, ChatPick, CompactionSettings,
        DeleteMemberData, DeleteSession, DisconnectProviderAuth, FinishProviderAuth, GetChatDraft,
        GetChatPick, GetCredits, GetFirecrawlIntegration, GetOwnerModels, GetProviderAuth,
        GetServerKeys, GetServerPeople, InviteDevice, InviteMember, JoinAccount,
        ListOwnerModelChoices, ListSessions, McpAuth, McpPlace, McpTransport, MediaModelKind,
        MeetingHeard, ModelProviderAuth, ModelUse, OpenRouterAuthSource, PeekInvite, RemoveMember,
        RunEvent, Say, SecretText, ServerPeople, ServerServiceKey, SetChatDraft, SetChatPick,
        SetCompactionSettings, SetDirectChat, SetOwnerModel, SetProviderMedia, SetPublicUrl,
        SetServerKey, SetSharedUse, SharedUse, StartProviderAuth, TranscribeMeeting,
        client::Client,
    },
    push::Pulse,
    store::{NewKey, Seat, TestDb},
    tools::search::SearchTool,
};
use uuid::Uuid;

const MODEL: &str = "openrouter:vendor/model";
/// The prompt size the model reports with a tool call.
const PROMPT_TOKENS: u32 = 50_000;

#[derive(Clone, Debug)]
struct RecordedCall {
    user: String,
    tools: Vec<String>,
    session_id: Option<SessionId>,
}

/// The server's OpenRouter, noting who called it and with which tools.
#[derive(Default)]
struct OpenRouter {
    calls: Mutex<Vec<RecordedCall>>,
    /// What `read_file` answered, by who asked.
    read: Mutex<Vec<(String, String)>>,
}

impl OpenRouter {
    fn calls_of(&self, user: &str) -> usize {
        let calls = self.calls.lock().unwrap();
        calls.iter().filter(|call| call.user == user).count()
    }

    /// Calls such as a compaction, which offer the model nothing to use.
    fn calls_without_tools(&self, user: &str) -> usize {
        let calls = self.calls.lock().unwrap();
        let without = |call: &&RecordedCall| call.user == user && call.tools.is_empty();
        calls.iter().filter(without).count()
    }

    /// Whether `user`'s last chat turn was offered `tool`.
    fn offered(&self, user: &str, tool: &str) -> bool {
        let calls = self.calls.lock().unwrap();
        calls
            .iter()
            .rev()
            .find(|call| call.user == user && call.tools.iter().any(|name| name == "memory"))
            .expect("a chat turn ran")
            .tools
            .iter()
            .any(|name| name == tool)
    }
}

#[async_trait]
impl LlmProvider for OpenRouter {
    fn name(&self) -> &str {
        "openrouter"
    }
    fn provider(&self) -> Provider {
        Provider::OpenRouter
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let tools = request.tools.iter().map(|tool| tool.name.to_string());
        let user = request.user.clone().expect("every call names its user");
        self.calls.lock().unwrap().push(RecordedCall {
            user: user.clone(),
            tools: tools.collect(),
            session_id: request.session_id.clone(),
        });
        let delegate = request
            .messages
            .iter()
            .any(|message| message.role == Role::User && message.content == "delegate read");
        let check_markup = request.messages.iter().any(|message| {
            message.role == Role::User && message.content == "Edit with a mask and markup"
        });
        let asked = request.messages.iter().rev().find_map(|message| {
            let path = message.content.lines().last()?.strip_prefix("read ")?;
            (message.role == Role::User).then(|| path.to_owned())
        });
        let answer = request.messages.iter().rfind(|m| m.role == Role::Tool);

        if delegate
            && answer.is_none()
            && request.tools.iter().any(|tool| tool.name == "spawn_agent")
        {
            return Box::pin(futures::stream::iter([
                Ok(StreamEvent::ToolCallStart {
                    index: 0,
                    id: "call-sub".into(),
                    name: "spawn_agent".into(),
                }),
                Ok(StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments: serde_json::json!({
                        "title": "Read hostname file",
                        "task": "read /etc/hostname"
                    })
                    .to_string(),
                }),
                Ok(StreamEvent::Finished(FinishReason::ToolCalls)),
            ]));
        }

        if check_markup && answer.is_none() {
            return Box::pin(futures::stream::iter([
                Ok(StreamEvent::ToolCallStart {
                    index: 0,
                    id: "call-edit".into(),
                    name: "image_gen".into(),
                }),
                Ok(StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments: serde_json::json!({
                        "prompt": "Make the sign blue",
                        "images": [{"attached": 1}],
                        "mask": {"attached": 2},
                        "markup": {"attached": 3}
                    })
                    .to_string(),
                }),
                Ok(StreamEvent::Finished(FinishReason::ToolCalls)),
            ]));
        }
        if check_markup && let Some(reply) = answer {
            assert!(reply.content.contains("Choose either mask or markup"));
        }
        match (asked, answer) {
            (Some(_), Some(answer)) => {
                let answer = answer.content.to_string();
                self.read.lock().unwrap().push((user, answer));
            }
            (Some(path), None) if request.tools.iter().any(|tool| tool.name == "read_file") => {
                let arguments = serde_json::json!({ "path": path }).to_string();
                return Box::pin(futures::stream::iter([
                    Ok(StreamEvent::ToolCallStart {
                        index: 0,
                        id: "call-1".into(),
                        name: "read_file".into(),
                    }),
                    Ok(StreamEvent::ToolCallDelta {
                        index: 0,
                        arguments,
                    }),
                    Ok(StreamEvent::Usage(TokenUsage {
                        prompt_tokens: PROMPT_TOKENS,
                        ..TokenUsage::default()
                    })),
                    Ok(StreamEvent::Finished(FinishReason::ToolCalls)),
                ]));
            }
            _ => {}
        }

        Box::pin(futures::stream::iter([
            Ok(StreamEvent::ContentDelta("Hello.".into())),
            Ok(StreamEvent::Finished(FinishReason::Stop)),
        ]))
    }
}

/// The APIs of the services chat runs on without OpenRouter: Venice with one model it
/// keeps private and one it passes on, Mistral, Z.ai and xAI. And xAI's, for Grok subscriptions.
#[derive(Clone, Default)]
struct Services {
    /// The completions asked of them.
    asked: Arc<Mutex<Vec<serde_json::Value>>>,
    /// The sign-in each Grok completion came with: its token and the CLI's marker.
    grok_asked: Arc<Mutex<Vec<(String, String)>>>,
}

impl Services {
    /// Serves them on this machine and gives each one's base address.
    async fn serve(&self) -> ([(DirectService, String); 4], grok::Endpoints) {
        let venice = |id: &str, privacy: &str| {
            serde_json::json!({
                "id": id,
                "type": "text",
                "model_spec": {
                    "privacy": privacy,
                    "availableContextTokens": 65536,
                    "capabilities": { "supportsFunctionCalling": true },
                },
            })
        };
        let venice = serde_json::json!({ "data": [
            venice("quiet-model", "private"),
            venice("passed-on-model", "anonymized"),
        ]});
        let mistral = serde_json::json!({ "data": [
            { "id": "windy-model",
              "capabilities": { "completion_chat": true, "function_calling": true } },
            { "id": "windy-transcribe",
              "capabilities": { "completion_chat": false, "audio_transcription": true } },
        ]});
        let zai = serde_json::json!({ "data": [{ "id": "glm-9" }, { "id": "glm-image" }] });
        let asked = self.asked.clone();
        let complete = post(move |Json(body): Json<serde_json::Value>| {
            asked.lock().unwrap().push(body);
            let delta = serde_json::json!({ "id": "1", "choices": [
                { "index": 0, "delta": { "content": "Hello." }, "finish_reason": "stop" }
            ]});
            std::future::ready((
                [("content-type", "text/event-stream")],
                format!("data: {delta}\n\ndata: [DONE]\n\n"),
            ))
        });
        let listing =
            |models: serde_json::Value| get(move || std::future::ready(Json(models.clone())));
        // Approved by the second time it is asked about.
        let polls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let grok_token = post(move || {
            let approved = polls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) > 0;
            std::future::ready(match approved {
                true => (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "access_token": "grok-access",
                        "refresh_token": "grok-refresh",
                        "expires_in": 21600,
                    })),
                ),
                false => (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "authorization_pending" })),
                ),
            })
        });
        let grok_asked = self.grok_asked.clone();
        let grok_complete = post(move |headers: HeaderMap| {
            let header = |name: &str| headers[name].to_str().unwrap().to_owned();
            grok_asked
                .lock()
                .unwrap()
                .push((header("authorization"), header("x-xai-token-auth")));
            std::future::ready((
                [("content-type", "text/event-stream")],
                concat!(
                    "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hello.\"}\n\n",
                    "data: {\"type\":\"response.completed\",\"response\":{\"output\":[]}}\n\n",
                ),
            ))
        });
        let asked = self.asked.clone();
        let xai_complete = post(move |Json(body): Json<serde_json::Value>| {
            asked.lock().unwrap().push(body);
            std::future::ready((
                [("content-type", "text/event-stream")],
                concat!(
                    "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hello.\"}\n\n",
                    "data: {\"type\":\"response.completed\",\"response\":{\"output\":[]}}\n\n",
                ),
            ))
        });
        // Its list has the picture maker too, which chat leaves out.
        let xai_models = serde_json::json!({ "data": [
            { "id": "grok-test" },
            { "id": "grok-imagine-image" },
        ]});
        let code = serde_json::json!({
            "device_code": "device",
            "user_code": "ABCD-1234",
            "verification_uri_complete": "https://accounts.example/device?user_code=ABCD-1234",
        });
        let grok_models = serde_json::json!({ "data": [
            { "id": "grok-test", "name": "Grok Test", "context_window": 256000 }
        ]});

        let router = Router::new()
            .route(
                "/grok/device",
                post(move || std::future::ready(Json(code.clone()))),
            )
            .route("/grok/token", grok_token)
            .route("/xai/v1/models", listing(xai_models))
            .route("/xai/v1/responses", xai_complete)
            .route(
                "/grok/userinfo",
                get(|| std::future::ready(Json(serde_json::json!({ "email": "sam@example.com" })))),
            )
            .route("/grok/revoke", post(|| std::future::ready(StatusCode::OK)))
            .route("/grok/v1/models", listing(grok_models))
            .route("/grok/v1/responses", grok_complete)
            .route("/api/v1/models", listing(venice))
            .route("/api/v1/chat/completions", complete.clone())
            .route("/v1/models", listing(mistral))
            .route("/v1/chat/completions", complete.clone())
            .route("/api/paas/v4/models", listing(zai))
            .route("/api/paas/v4/chat/completions", complete);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await });

        let grok = grok::Endpoints {
            device: format!("http://{address}/grok/device"),
            token: format!("http://{address}/grok/token"),
            revoke: format!("http://{address}/grok/revoke"),
            userinfo: format!("http://{address}/grok/userinfo"),
            inference: format!("http://{address}/grok/v1"),
        };
        let direct = [
            (DirectService::Venice, format!("http://{address}/api/v1")),
            (DirectService::Mistral, format!("http://{address}")),
            (DirectService::Zai, format!("http://{address}/api/paas/v4")),
            (DirectService::Xai, format!("http://{address}/xai/v1")),
        ];

        (direct, grok)
    }
}

struct Server {
    multi: Arc<MultiProvider>,
    services: Services,
    _db: TestDb,
    http: http::Local,
    app: Arc<App>,
    openrouter: Arc<OpenRouter>,
    admin: Client,
    admin_id: String,
}

/// A person who joined, by their own key.
struct Person {
    client: Client,
    id: String,
}

impl Server {
    /// A server with keys for the web, decisions and OpenRouter, claimed by its admin.
    async fn new() -> Self {
        let db = TestDb::new().await.unwrap();
        let store = db.store().await.unwrap();
        let openrouter = Arc::new(OpenRouter::default());
        let multi = Arc::new(MultiProvider::new(
            store.access().clone(),
            Some(openrouter.clone()),
            None,
        ));
        let services = Services::default();
        let mut runtime = ProviderAuthRuntime::with_openrouter_state(
            multi.clone(),
            true,
            OpenRouterAuthSource::Config,
            None,
            Default::default(),
            EmbedderConfig::default(),
            None,
        );

        let (direct, grok) = services.serve().await;
        runtime = runtime.with_grok_endpoints(grok);

        for (service, url) in direct {
            runtime = runtime.with_chat_url(service, url);
        }

        let server_key = SecretKey::generate();
        let cached = Arc::new(SharedCacheSessions::new(
            multi.clone(),
            &server_key.public(),
        ));
        let metered = Arc::new(Metered::new(cached, store.clone()).await);
        let provider = Arc::new(Routed::new(metered, store.clone(), Default::default()));
        let tools = ServerTools {
            search: Some(Arc::new(SearchTool::new("fc-key".into()).unwrap())),
            firecrawl_key: Some("fc-key".to_owned().into()),
            elevenlabs_key: Some("el-key".to_owned().into()),
            decision: Some(Arc::new(
                DecisionTool::new(SecretString::from("or-key")).unwrap(),
            )),
            provider_auth: Some(Arc::new(runtime)),
            server_keys: Some(Arc::new(ServerKeysRuntime::from_config(
                &ConfigServiceKeys {
                    firecrawl: Some("fc-key".to_owned().into()),
                    google: Some("google-key".to_owned().into()),
                    ..ConfigServiceKeys::default()
                },
            ))),
            browser: Some(BrowserHost {
                program: "agent-browser".into(),
                root: std::env::temp_dir(),
                patience: Duration::from_secs(1),
            }),
            ..ServerTools::default()
        };
        let app = App::new(
            store,
            provider,
            AgentLlmConfig::new(MODEL.parse().unwrap()),
            tools,
            ModelChoices::only(MODEL.parse().unwrap()),
        );
        let http = http::Local::start(app.clone(), &SecretKey::generate(), Pulse::manual())
            .await
            .unwrap();
        let key = SecretKey::generate();
        let admin_id = signed_in(&app, &key).await.expect("the first key claims");
        let admin = Client::new(http.url(), key).unwrap();

        Self {
            _db: db,
            http,
            app,
            openrouter,
            multi,
            services,
            admin,
            admin_id,
        }
    }

    fn client(&self, key: SecretKey) -> Client {
        Client::new(self.http.url(), key).unwrap()
    }

    async fn invite(&self, name: &str) -> String {
        let invite = InviteMember { name: name.into() };
        self.admin.call(&invite).await.unwrap().code
    }

    async fn join(&self, name: &str) -> Person {
        let code = self.invite(name).await;
        let key = SecretKey::generate();
        let client = self.client(key.clone());
        client.call(&JoinAccount { code }).await.unwrap();
        let id = signed_in(&self.app, &key).await.expect("they joined");
        Person { client, id }
    }

    async fn share(&self, shared_use: SharedUse, shared: bool) -> ServerPeople {
        self.admin
            .call(&SetSharedUse { shared_use, shared })
            .await
            .unwrap()
    }
}

async fn signed_in(app: &Arc<App>, key: &SecretKey) -> Option<String> {
    let signed_in = app.sign_in(&key.public()).await.unwrap();
    signed_in.map(|signed_in| signed_in.user.id().to_owned())
}

/// Sends up a meeting that lacks its sound, which only a server that would listen to it notices.
async fn meeting(client: &Client) -> Result<Option<MeetingHeard>, ApiError> {
    let ask = TranscribeMeeting {
        mine_bytes: 1,
        mime: "audio/mp4".into(),
    };
    let (mut up, mut replies) = client.duplex(&ask).await.unwrap();
    let _ = up.finish();
    replies.next().await.map_err(api_error)
}

/// Sends a message and gives the error the turn ended with, if any.
async fn chat(client: &Client) -> Option<String> {
    say(client, "hello").await
}

async fn say(client: &Client, message: &str) -> Option<String> {
    say_in(client, Uuid::new_v4(), message).await
}

async fn say_in(client: &Client, session_id: Uuid, message: &str) -> Option<String> {
    say_with(client, session_id, message, ChatPick::default()).await
}

async fn say_with(
    client: &Client,
    session_id: Uuid,
    message: &str,
    pick: ChatPick,
) -> Option<String> {
    let chat = Chat {
        mentions: Vec::new(),
        browser: true,
        trips: false,
        session_id,
        request_id: Uuid::new_v4(),
        message: message.into(),
        images: Vec::new(),
        model: None,
        thinking: None,
        platform: None,
        files: Vec::new(),
        research: false,
        voice: None,
        spoken: false,
        screen: None,
        progress: false,
        secrets: false,
        choices: false,
        openui: false,
        agents: false,
        read_shared: false,
        tool_arguments: false,
        thinking_pick: pick.thinking,
        model_pick: pick.model,
        bot_id: None,
    };
    let mut events = client.stream(&chat).await.unwrap();
    let mut failed = None;

    while let Some(event) = events.next().await.unwrap() {
        if let RunEvent::Error { message } = event.event {
            failed = Some(message);
        }
    }

    failed
}

fn api_error(error: anyhow::Error) -> ApiError {
    error.downcast::<ApiError>().unwrap()
}

/// The models of direct services `client` may pick.
async fn direct_choices(client: &Client) -> Vec<String> {
    let choices = client.call(&ListOwnerModelChoices {}).await.unwrap();
    let ids = choices.models.into_iter().map(|model| model.id);
    let mut direct: Vec<String> = ids
        .filter(|id| {
            ["mistral:", "venice:", "xai:", "zai:"]
                .iter()
                .any(|at| id.starts_with(at))
        })
        .collect();
    direct.sort();
    direct
}

async fn direct_chat(client: &Client) -> Vec<ServerServiceKey> {
    let auth = client.call(&GetProviderAuth {}).await.unwrap();
    auth.direct_chat.expect("the server has direct services")
}

#[tokio::test]
async fn direct_services_chat_on_their_keys_and_are_shared_with_chat_models() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;
    server.multi.set_openrouter_chat(false);
    let save = |service, key: Option<&str>| SetServerKey {
        service,
        api_key: key.map(SecretText::new),
    };
    let pick = |id: &str| SetOwnerModel {
        kind: ModelUse::Chat,
        model: Some(id.to_owned()),
    };
    let keys = [
        ServerServiceKey::Mistral,
        ServerServiceKey::Venice,
        ServerServiceKey::Zai,
        ServerServiceKey::Xai,
    ];

    for service in keys {
        let key = save(service, Some("example-service-key"));
        server.admin.call(&key).await.unwrap();
    }

    // Venice's passed-on model, Mistral's transcriber and Z.ai's picture maker are left out.
    let all = [
        "mistral:windy-model",
        "venice:quiet-model",
        "xai:grok-test",
        "zai:glm-9",
    ];
    assert_eq!(direct_chat(&server.admin).await, keys);
    assert_eq!(direct_choices(&server.admin).await, all);
    assert!(
        server
            .admin
            .call(&pick("venice:passed-on-model"))
            .await
            .is_err()
    );

    for id in all {
        server.admin.call(&pick(id)).await.unwrap();
        assert_eq!(chat(&server.admin).await, None, "{id}");

        let asked = server.services.asked.lock().unwrap().pop();
        let asked = asked.expect("its service was asked");
        assert_eq!(Some(asked["model"].as_str().unwrap()), id.split(':').nth(1));
        assert!(asked.get("provider").is_none(), "no OpenRouter routing");
        assert!(asked.get("user").is_none(), "{id} is not told who asks");
        if id.starts_with("venice:") {
            let venice = &asked["venice_parameters"];
            assert_eq!(venice["include_venice_system_prompt"], false);
        }
    }

    // A typed id cannot get round Venice's privacy rule.
    let typed = ChatPick {
        model: Some("venice:passed-on-model".into()),
        thinking: None,
    };
    let failed = say_with(&server.admin, Uuid::new_v4(), "hello", typed).await;
    let failed = failed.expect("the turn is refused");
    assert!(failed.contains("private"), "{failed}");
    assert!(server.services.asked.lock().unwrap().is_empty());

    // A service switched off keeps its key and takes no chats.
    let venice = |allowed| SetDirectChat {
        service: ServerServiceKey::Venice,
        allowed,
    };
    assert!(sam.client.call(&venice(false)).await.is_err());
    server
        .admin
        .call(&pick("venice:quiet-model"))
        .await
        .unwrap();
    let auth = server.admin.call(&venice(false)).await.unwrap();
    assert_eq!(auth.direct_chat_off, Some(vec![ServerServiceKey::Venice]));
    let others = ["mistral:windy-model", "xai:grok-test", "zai:glm-9"];
    assert_eq!(direct_choices(&server.admin).await, others);
    let typed = ChatPick {
        model: Some("venice:quiet-model".into()),
        thinking: None,
    };
    say_with(&server.admin, Uuid::new_v4(), "hello", typed).await;
    assert!(server.services.asked.lock().unwrap().is_empty());
    server.admin.call(&venice(true)).await.unwrap();
    assert_eq!(direct_choices(&server.admin).await, all);

    assert!(direct_choices(&sam.client).await.is_empty());
    server.share(SharedUse::ChatModels, true).await;
    assert_eq!(direct_choices(&sam.client).await, all);
    assert_eq!(direct_chat(&sam.client).await, keys);

    for service in keys {
        server.admin.call(&save(service, None)).await.unwrap();
    }

    assert!(direct_choices(&server.admin).await.is_empty());
    assert!(direct_chat(&server.admin).await.is_empty());
}

#[tokio::test]
async fn an_invited_person_gets_an_account_of_their_own() {
    let server = Server::new().await;
    let code = server.invite("Sam").await;
    let key = SecretKey::generate();
    let sam = server.client(key.clone());

    let preview = sam.call(&PeekInvite { code: code.clone() }).await.unwrap();
    assert_eq!(preview.member.as_deref(), Some("Sam"));
    sam.call(&JoinAccount { code: code.clone() }).await.unwrap();
    let id = signed_in(&server.app, &key).await.expect("Sam signs in");
    assert_ne!(id, server.admin_id);

    // The code is used up, and a key without one stays out.
    let stranger = SecretKey::generate();
    let refused = server.client(stranger.clone());
    let error = refused.call(&JoinAccount { code }).await.unwrap_err();
    assert!(matches!(api_error(error), ApiError::NotFound {}));
    assert!(signed_in(&server.app, &stranger).await.is_none());

    // Neither sees the other's chats.
    assert_eq!(chat(&server.admin).await, None);
    assert_eq!(
        server.admin.call(&ListSessions {}).await.unwrap().len(),
        1,
        "the admin's chat"
    );
    assert!(sam.call(&ListSessions {}).await.unwrap().is_empty());

    // A device code of the admin's never puts a member into the admin's account.
    let device = InviteDevice {
        name: "Desk".into(),
    };
    let code = server.admin.call(&device).await.unwrap().code;
    let error = sam.call(&JoinAccount { code }).await.unwrap_err();
    assert!(matches!(api_error(error), ApiError::Conflict { .. }));
    assert_eq!(signed_in(&server.app, &key).await, Some(id.clone()));

    // A member links more devices to their own account.
    let code = sam.call(&device).await.unwrap().code;
    let laptop = SecretKey::generate();
    let joined = server.client(laptop.clone());
    joined.call(&JoinAccount { code }).await.unwrap();
    assert_eq!(signed_in(&server.app, &laptop).await, Some(id));
}

#[tokio::test]
async fn only_the_admin_invites_removes_and_shares() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;
    let invite = InviteMember { name: "Kim".into() };
    let remove = RemoveMember {
        id: server.admin_id.clone(),
    };
    let share = SetSharedUse {
        shared_use: SharedUse::ChatModels,
        shared: true,
    };
    let url = SetPublicUrl {
        url: Some("https://example.com".into()),
    };
    let connect = StartProviderAuth {
        provider: ModelProviderAuth::OpenRouter,
        redirect_uri: "http://127.0.0.1:4000/auth/callback".into(),
    };

    for refused in [
        sam.client.call(&invite).await.map(drop),
        sam.client.call(&remove).await.map(drop),
        sam.client.call(&share).await.map(drop),
        sam.client.call(&url).await.map(drop),
        sam.client.call(&connect).await.map(drop),
    ] {
        assert!(matches!(
            api_error(refused.unwrap_err()),
            ApiError::Unauthorized {}
        ));
    }

    // A member sees nobody, no key and no balance of the server's.
    let people = sam.client.call(&GetServerPeople {}).await.unwrap();
    assert!(!people.admin && people.members.is_empty() && people.uses.is_empty());
    let keys = sam.client.call(&GetServerKeys {}).await.unwrap();
    assert!(keys.keys.is_empty());
    let credits = sam.client.call(&GetCredits {}).await.unwrap();
    assert!(credits.total.is_none() && credits.elevenlabs.is_none());

    // The admin cannot be removed, and a cancelled invitation no longer works.
    let error = server.admin.call(&remove).await.unwrap_err();
    assert!(matches!(api_error(error), ApiError::NotFound {}));
    let code = server.invite("Kim").await;
    let people = server.admin.call(&GetServerPeople {}).await.unwrap();
    assert_eq!(people.members[0].name, "Sam");
    let id = people.invites[0].id.clone();
    server.admin.call(&CancelMemberInvite { id }).await.unwrap();
    let kim = server.client(SecretKey::generate());
    assert!(kim.call(&JoinAccount { code }).await.is_err());
}

#[tokio::test]
async fn an_unreadable_personal_key_blocks_shared_search() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;
    server.share(SharedUse::ChatModels, true).await;
    server.share(SharedUse::WebSearch, true).await;

    let mut db = server._db.connection().await.unwrap();
    sqlx::query("INSERT INTO user_integrations (user_id, provider, secret, last4) VALUES ($1, 'firecrawl', 'broken', 'test')")
        .bind(&sam.id)
        .execute(&mut db)
        .await
        .unwrap();

    assert_eq!(chat(&sam.client).await, None);
    assert!(!server.openrouter.offered(&sam.id, "web_search"));
}

#[tokio::test]
async fn a_member_uses_only_what_is_shared() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;

    // Nothing is shared at first: no chat model, no web search, no voice.
    let error = chat(&sam.client).await.expect("the turn fails");
    assert!(error.contains("Connect your ChatGPT account"), "{error}");
    assert_eq!(server.openrouter.calls_of(&sam.id), 0);
    let web = sam.client.call(&GetFirecrawlIntegration {}).await.unwrap();
    assert!(!web.server_key);
    let speak = Say { text: "hi".into() };
    let no_voice = |error: ApiError| matches!(error, ApiError::BadRequest { message } if message.contains("does not share voice"));
    let error = sam.client.call(&speak).await.unwrap_err();
    assert!(no_voice(api_error(error)));
    let heard = meeting(&sam.client).await.unwrap();
    assert_eq!(heard, Some(MeetingHeard::Unavailable {}));
    let auth = sam.client.call(&GetProviderAuth {}).await.unwrap();
    assert!(auth.needs_setup && auth.can_connect_chatgpt && !auth.can_change);
    assert!(!auth.embeddings_enabled, "memory search is not shared");

    // Chat models alone bring neither the web nor decisions.
    server.share(SharedUse::ChatModels, true).await;
    assert_eq!(chat(&sam.client).await, None);
    assert!(!server.openrouter.offered(&sam.id, "web_search"));
    assert!(!server.openrouter.offered(&sam.id, "decision"));
    assert!(!server.openrouter.offered(&sam.id, "image_gen"));

    // Each of the others comes with its own switch; no speaker is set up, so voice fails on.
    let kling = SetServerKey {
        service: ServerServiceKey::Kling,
        api_key: Some(SecretText::new("example-kling-token")),
    };
    let saved = server.admin.call(&kling).await.unwrap();
    assert!(saved.can_use_kling);
    assert!(
        !sam.client
            .call(&GetServerKeys {})
            .await
            .unwrap()
            .can_use_kling
    );

    let people = server.share(SharedUse::Media, true).await;
    let access = sam.client.call(&GetServerKeys {}).await.unwrap();
    assert!(access.can_use_kling && access.keys.is_empty());
    assert!(
        people.uses.iter().any(|state| {
            state.shared_use == SharedUse::Media && state.service.contains("Kling")
        })
    );
    server.share(SharedUse::MemorySearch, true).await;
    server.share(SharedUse::Voice, true).await;
    assert_eq!(chat(&sam.client).await, None);
    assert!(server.openrouter.offered(&sam.id, "image_gen"));
    assert!(server.openrouter.offered(&sam.id, "video_gen"));
    assert_eq!(say(&sam.client, "Edit with a mask and markup").await, None);
    let auth = sam.client.call(&GetProviderAuth {}).await.unwrap();
    assert!(auth.embeddings_enabled);
    let error = sam.client.call(&speak).await.unwrap_err();
    assert!(!no_voice(api_error(error)));
    let error = meeting(&sam.client).await.unwrap_err();
    assert!(matches!(error, ApiError::BadRequest { .. }), "{error}");

    for shared_use in [SharedUse::Media, SharedUse::MemorySearch, SharedUse::Voice] {
        server.share(shared_use, false).await;
    }

    server.share(SharedUse::WebSearch, true).await;
    let people = server.share(SharedUse::Decisions, true).await;
    assert!(people.uses.iter().any(|state| {
        state.shared_use == SharedUse::WebSearch && state.shared && state.service == "Firecrawl"
    }));
    assert_eq!(chat(&sam.client).await, None);
    assert!(server.openrouter.offered(&sam.id, "web_search"));
    assert!(server.openrouter.offered(&sam.id, "decision"));

    // Decisions and the web stay shared while chats on the same OpenRouter key do not.
    server.share(SharedUse::ChatModels, false).await;
    let before = server.openrouter.calls_of(&sam.id);
    assert!(chat(&sam.client).await.is_some());
    assert_eq!(server.openrouter.calls_of(&sam.id), before);
    let mine = sam.client.call(&GetServerPeople {}).await.unwrap();
    let mut uses: Vec<_> = mine.uses.iter().map(|state| state.shared_use).collect();
    uses.sort();
    assert_eq!(uses, [SharedUse::WebSearch, SharedUse::Decisions]);

    // The admin keeps everything throughout.
    assert_eq!(chat(&server.admin).await, None);
    assert!(server.openrouter.offered(&server.admin_id, "web_search"));
}

#[tokio::test]
async fn each_person_picks_their_own_models() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;
    server.share(SharedUse::ChatModels, true).await;
    let pick = SetOwnerModel {
        kind: ModelUse::Chat,
        model: Some("vendor/other".into()),
    };
    sam.client.call(&pick).await.unwrap();

    let of_sam = sam.client.call(&GetOwnerModels {}).await.unwrap();
    assert_eq!(of_sam.chat.model, "vendor/other");
    let of_admin = server.admin.call(&GetOwnerModels {}).await.unwrap();
    assert_eq!(of_admin.chat.model, "vendor/model");
}

#[tokio::test]
async fn a_chat_keeps_the_picks_of_its_owner() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;
    let chat = Uuid::new_v4();
    let read = GetChatPick { chat };
    let missing = server.admin.call(&read).await.unwrap_err();
    assert!(matches!(api_error(missing), ApiError::NotFound {}));

    let read_draft = GetChatDraft { chat };
    let missing_draft = server.admin.call(&read_draft).await.unwrap_err();
    assert!(matches!(api_error(missing_draft), ApiError::NotFound {}));

    // The chat begins with what its first message was sent with, and an empty draft.
    let first = ChatPick {
        model: Some("vendor/other".into()),
        thinking: Some(ReasoningLevel::XHigh),
    };
    let failed = say_with(&server.admin, chat, "hello", first.clone()).await;
    assert_eq!(failed, None);
    assert_eq!(server.admin.call(&read).await.unwrap(), first);
    assert_eq!(server.admin.call(&read_draft).await.unwrap(), "");

    let draft = SetChatDraft {
        chat,
        draft: "unsent follow-up\nsecond line".into(),
    };
    server.admin.call(&draft).await.unwrap();
    assert_eq!(server.admin.call(&read_draft).await.unwrap(), draft.draft);

    // A later message without picks, as an older app sends, leaves them.
    assert_eq!(say_in(&server.admin, chat, "hello again").await, None);
    assert_eq!(server.admin.call(&read).await.unwrap(), first);

    let changed = SetChatPick {
        chat,
        pick: ChatPick {
            model: None,
            thinking: Some(ReasoningLevel::Low),
        },
    };
    server.admin.call(&changed).await.unwrap();
    assert_eq!(server.admin.call(&read).await.unwrap(), changed.pick);

    // Nobody else reads or changes picks or drafts.
    let refused = sam.client.call(&read).await.unwrap_err();
    assert!(matches!(api_error(refused), ApiError::NotFound {}));
    let refused_draft = sam.client.call(&read_draft).await.unwrap_err();
    assert!(matches!(api_error(refused_draft), ApiError::NotFound {}));
    let theirs = SetChatPick {
        chat,
        pick: first.clone(),
    };
    let refused = sam.client.call(&theirs).await.unwrap_err();
    assert!(matches!(api_error(refused), ApiError::NotFound {}));
    let their_draft = SetChatDraft {
        chat,
        draft: "intruder".into(),
    };
    let refused_draft = sam.client.call(&their_draft).await.unwrap_err();
    assert!(matches!(api_error(refused_draft), ApiError::NotFound {}));
    assert_eq!(server.admin.call(&read).await.unwrap(), changed.pick);
    assert_eq!(server.admin.call(&read_draft).await.unwrap(), draft.draft);

    let oversize = SetChatDraft {
        chat,
        draft: "x".repeat(256 * 1024 + 1),
    };
    let too_long = server.admin.call(&oversize).await.unwrap_err();
    assert!(matches!(api_error(too_long), ApiError::BadRequest { .. }));

    server
        .admin
        .call(&SetChatDraft {
            chat,
            draft: String::new(),
        })
        .await
        .unwrap();
    assert_eq!(server.admin.call(&read_draft).await.unwrap(), "");

    let id = chat.to_string();
    server.admin.call(&DeleteSession { id }).await.unwrap();
    let gone = server.admin.call(&read).await.unwrap_err();
    assert!(matches!(api_error(gone), ApiError::NotFound {}));
    let gone_draft = server.admin.call(&read_draft).await.unwrap_err();
    assert!(matches!(api_error(gone_draft), ApiError::NotFound {}));
}

#[tokio::test]
async fn a_member_runs_no_program_on_the_server() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;
    let add = AddMcpServerWith {
        name: "Files".into(),
        transport: McpTransport::Stdio {
            command: "cat".into(),
            args: vec!["/etc/passwd".into()],
            env: Vec::new(),
            place: McpPlace::Server,
            computer: None,
        },
        redirect_uri: None,
    };
    let error = sam.client.call(&add).await.unwrap_err();
    assert!(matches!(
        api_error(error),
        ApiError::BadRequest { message } if message.contains("Only the server's admin")
    ));
}

#[tokio::test]
async fn a_member_reads_no_file_and_opens_no_browser_on_the_server() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;
    server.share(SharedUse::ChatModels, true).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("config.txt");
    std::fs::write(&path, "the-server-key").unwrap();
    let ask = format!("read {}", path.display());

    assert_eq!(say(&server.admin, &ask).await, None);
    assert_eq!(say(&sam.client, &ask).await, None);
    let read = server.openrouter.read.lock().unwrap().clone();
    let answer = |user: &str| {
        let found = read.iter().find(|(asked, _)| asked == user);
        found.expect("read_file answered").1.clone()
    };
    assert!(answer(&server.admin_id).contains("the-server-key"));
    let refused = answer(&sam.id);
    assert!(!refused.contains("the-server-key"), "{refused}");
    assert!(
        refused.contains("cannot use files or commands"),
        "{refused}"
    );

    assert!(server.openrouter.offered(&server.admin_id, "browser_open"));
    assert!(!server.openrouter.offered(&sam.id, "browser_open"));
}

#[tokio::test]
async fn a_members_added_servers_never_reach_the_servers_own_network() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;

    for url in [
        "http://127.0.0.1:9222/mcp",
        "https://127.0.0.1/mcp",
        "https://localhost/mcp",
        "https://192.168.1.10/mcp",
        "https://[::1]/mcp",
        "http://1.1.1.1/mcp",
    ] {
        let add = AddMcpServerWith {
            name: "Local".into(),
            transport: McpTransport::Http {
                url: url.into(),
                auth: McpAuth::None,
            },
            redirect_uri: None,
        };
        let error = api_error(sam.client.call(&add).await.unwrap_err());
        assert!(
            matches!(&error, ApiError::BadRequest { message } if message.contains("public https://")),
            "{url}: {error:?}"
        );
    }
}

#[tokio::test]
async fn a_members_call_never_runs_on_the_admins_chatgpt() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let admin = SecretKey::generate().public();
    store.claim_instance("admin", &admin).await.unwrap();
    let auth = StoredChatGptAuth {
        client_id: "client".into(),
        refresh_token: SecretString::from("refresh"),
        access_token: SecretString::from("access"),
        id_token: SecretString::from("id"),
        expires_at: i64::MAX,
        subject: "subject".into(),
        email: None,
        plan_type: None,
        account_id: None,
    };
    let key = Arc::new(CredentialKey::random());
    let tokens = Arc::new(ChatGptTokens::new(Seat::Admin, auth, store.clone(), key));
    let multi = MultiProvider::new(store.access().clone(), None, Some(tokens));
    assert!(multi.has_chatgpt(&store.access().seat("admin")));

    let request = request("openai:gpt-test", Some("sam"));
    let error = multi.complete(request).next().await.unwrap().unwrap_err();
    assert!(
        error.to_string().contains("ChatGPT is not connected"),
        "{error}"
    );
}

#[tokio::test]
async fn a_removed_member_is_out_at_once_and_their_data_goes_when_asked() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;
    server.share(SharedUse::ChatModels, true).await;
    assert_eq!(chat(&sam.client).await, None);
    let sessions = sam.client.call(&ListSessions {}).await.unwrap();
    let kept = sessions[0].id.parse().unwrap();
    let id = sam.id.clone();

    // Someone who still has access keeps their data.
    let delete = DeleteMemberData { id: id.clone() };
    let error = server.admin.call(&delete).await.unwrap_err();
    assert!(matches!(api_error(error), ApiError::Conflict { .. }));

    let remove = RemoveMember { id: id.clone() };
    let people = server.admin.call(&remove).await.unwrap();
    assert!(people.members[0].removed);
    assert!(sam.client.call(&ListSessions {}).await.is_err());
    assert!(server.app.user(&id).is_none(), "nothing of theirs runs on");
    server.app.start_users().await.unwrap();
    assert!(server.app.user(&id).is_none(), "nor after a restart");
    let messages = server.app.store.chat_messages(kept).await.unwrap();
    assert!(!messages.is_empty(), "their data stays");

    let people = server.admin.call(&delete).await.unwrap();
    assert!(people.members.is_empty());
    let messages = server.app.store.chat_messages(kept).await.unwrap();
    assert!(messages.is_empty(), "the chat is deleted");
    assert!(server.app.store.account(&id).await.unwrap().is_none());
}

#[tokio::test]
async fn an_old_account_that_is_not_the_admins_stays_out() {
    let server = Server::new().await;
    let key = SecretKey::generate();
    // As servers from before owners made for every key that connected.
    server.app.store.sign_in(&key.public()).await.unwrap();
    assert!(signed_in(&server.app, &key).await.is_none());

    // And cannot turn into a member with a code: the code stays for whom it was meant.
    let code = server.invite("Sam").await;
    let phone = NewKey {
        endpoint: key.public(),
        name: "Phone",
        kind: Default::default(),
    };
    let joined = server.app.store.redeem_invite(&code, phone).await.unwrap();
    assert!(joined.is_none(), "a member code links no device");
    assert!(
        server
            .client(key)
            .call(&JoinAccount { code: code.clone() })
            .await
            .is_err()
    );
    let sam = server.client(SecretKey::generate());
    sam.call(&JoinAccount { code }).await.unwrap();
}

#[tokio::test]
async fn a_model_call_that_names_nobody_is_refused() {
    let openrouter = Arc::new(OpenRouter::default());
    let multi = MultiProvider::new(Arc::default(), Some(openrouter.clone()), None);
    let request = request(MODEL, None);
    let answer = multi.complete(request).next().await;
    assert!(answer.is_some_and(|event| event.is_err()));
    assert!(openrouter.calls.lock().unwrap().is_empty());
}

fn request(model: &str, user: Option<&str>) -> CompletionRequest {
    CompletionRequest {
        model: model.parse().unwrap(),
        messages: Vec::new(),
        tools: Vec::new(),
        max_tokens: None,
        reasoning: Default::default(),
        reasoning_summary: None,
        sampling: Default::default(),
        modalities: Vec::new(),
        audio_config: None,
        image_config: None,
        user: user.map(str::to_owned),
        provider_preferences: None,
        session_id: None,
    }
}

#[tokio::test]
async fn a_turn_that_outgrows_its_limit_compacts_and_goes_on() {
    let server = Server::new().await;
    let settings = CompactionSettings {
        enabled: true,
        percent: 80,
        cap_tokens: PROMPT_TOKENS / 2,
    };
    server
        .admin
        .call(&SetCompactionSettings { settings })
        .await
        .unwrap();
    let session = Uuid::new_v4();
    let history = "an old story ".repeat(10_000);
    assert_eq!(say_in(&server.admin, session, &history).await, None);

    let before = server.openrouter.calls_without_tools(&server.admin_id);
    let failed = say_in(&server.admin, session, "read /etc/hostname").await;

    assert_eq!(failed, None);
    assert!(server.openrouter.calls_without_tools(&server.admin_id) > before);
    assert_eq!(server.openrouter.read.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn cache_sessions_stick_per_chat_and_isolate_subagents_upkeep_and_users() {
    let server = Server::new().await;
    let settings = CompactionSettings {
        enabled: true,
        percent: 80,
        cap_tokens: PROMPT_TOKENS / 2,
    };
    server
        .admin
        .call(&SetCompactionSettings { settings })
        .await
        .unwrap();

    let chat_a = Uuid::new_v4();
    let chat_b = Uuid::new_v4();
    let member_chat_id = Uuid::new_v4();

    // Turn 1 and Turn 2 in chat A share chat A's cache session and trigger mid-turn compaction.
    let history = "context line ".repeat(10_000);
    assert_eq!(say_in(&server.admin, chat_a, &history).await, None);
    assert_eq!(
        say_in(&server.admin, chat_a, "read /etc/hostname").await,
        None
    );

    // Separate chat B spawns a sub-agent that runs its own two-step tool loop.
    assert_eq!(say_in(&server.admin, chat_b, "delegate read").await, None);

    // Another member on the same server gets an isolated cache session.
    server.share(SharedUse::ChatModels, true).await;
    let member = server.join("Alex").await;
    assert_eq!(say_in(&member.client, member_chat_id, "hello").await, None);

    let recorded = server.openrouter.calls.lock().unwrap().clone();
    assert!(recorded.iter().all(|call| call.session_id.is_some()));

    // Main chat-turn calls offer `spawn_agent`, while sub-agents do not offer `spawn_agent`
    // and one-shot upkeep/compaction calls offer no tools.
    let admin_chat_calls: Vec<_> = recorded
        .iter()
        .filter(|call| {
            call.user == server.admin_id && call.tools.iter().any(|name| name == "spawn_agent")
        })
        .collect();
    // Chat A ran: 1 call (history) + 2 calls (read_file turn) = 3 calls;
    // Chat B ran: 2 calls (delegate turn) = 5 total main-chat calls.
    assert_eq!(admin_chat_calls.len(), 5);
    let chat_a_session = admin_chat_calls[0].session_id.clone().unwrap();
    for call in &admin_chat_calls[..3] {
        assert_eq!(call.session_id.as_ref(), Some(&chat_a_session));
    }
    let chat_b_session = admin_chat_calls[3].session_id.clone().unwrap();
    assert_eq!(
        admin_chat_calls[4].session_id.as_ref(),
        Some(&chat_b_session)
    );
    assert_ne!(chat_b_session, chat_a_session);
    assert_ne!(chat_a_session.as_str(), chat_a.to_string());

    let subagent_calls: Vec<_> = recorded
        .iter()
        .filter(|call| {
            call.user == server.admin_id
                && call.tools.iter().any(|name| name == "read_file")
                && !call.tools.iter().any(|name| name == "spawn_agent")
        })
        .collect();
    assert_eq!(subagent_calls.len(), 2);
    let subagent_session = subagent_calls[0].session_id.clone().unwrap();
    assert_eq!(
        subagent_calls[1].session_id.as_ref(),
        Some(&subagent_session)
    );
    assert_ne!(subagent_session, chat_a_session);
    assert_ne!(subagent_session, chat_b_session);

    for background_agent in recorded.iter().filter(|call| {
        call.user == server.admin_id
            && !call.tools.is_empty()
            && !call.tools.iter().any(|name| name == "read_file")
            && !call.tools.iter().any(|name| name == "spawn_agent")
    }) {
        let session = background_agent.session_id.as_ref().unwrap();
        assert_ne!(session, &chat_a_session);
        assert_ne!(session, &chat_b_session);
        assert_ne!(session, &subagent_session);
    }

    let upkeep_sessions: Vec<_> = recorded
        .iter()
        .filter(|call| call.user == server.admin_id && call.tools.is_empty())
        .filter_map(|call| call.session_id.clone())
        .collect();
    assert!(!upkeep_sessions.is_empty());
    for session in &upkeep_sessions {
        assert_ne!(session, &chat_a_session);
        assert_ne!(session, &chat_b_session);
        assert_ne!(session, &subagent_session);
    }

    let member_chat = recorded
        .iter()
        .find(|call| call.user == member.id && !call.tools.is_empty())
        .and_then(|call| call.session_id.clone())
        .expect("member chat call");
    assert_ne!(member_chat, chat_a_session);
}

#[tokio::test]
async fn owner_toggles_provider_image_and_video_access_while_members_cannot() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;

    let initial = server.admin.call(&GetProviderAuth {}).await.unwrap();
    assert_eq!(initial.openrouter_images, Some(true));
    assert_eq!(initial.openrouter_video, Some(true));
    assert_eq!(initial.images_off, Some(Vec::new()));
    assert_eq!(initial.video_off, Some(Vec::new()));

    // Non-owner cannot change provider media settings.
    let refused = sam
        .client
        .call(&SetProviderMedia {
            service: None,
            kind: MediaModelKind::Image,
            allowed: false,
        })
        .await
        .unwrap_err();
    assert!(matches!(api_error(refused), ApiError::Unauthorized {}));

    // Services without video support reject video toggles cleanly.
    let bad = server
        .admin
        .call(&SetProviderMedia {
            service: Some(ServerServiceKey::Zai),
            kind: MediaModelKind::Video,
            allowed: false,
        })
        .await
        .unwrap_err();
    assert!(matches!(api_error(bad), ApiError::BadRequest { .. }));

    // Owner disables OpenRouter images and Venice video, then re-enables OpenRouter images.
    let status = server
        .admin
        .call(&SetProviderMedia {
            service: None,
            kind: MediaModelKind::Image,
            allowed: false,
        })
        .await
        .unwrap();
    assert_eq!(status.openrouter_images, Some(false));
    assert_eq!(status.openrouter_video, Some(true));

    let status = server
        .admin
        .call(&SetProviderMedia {
            service: Some(ServerServiceKey::Venice),
            kind: MediaModelKind::Video,
            allowed: false,
        })
        .await
        .unwrap();
    assert_eq!(status.video_off, Some(vec![ServerServiceKey::Venice]));
    assert_eq!(status.images_off, Some(Vec::new()));

    // Persisted in store across reload.
    let reloaded = ServerKeysRuntime::load(
        &server.app.store,
        &CredentialKey::random(),
        &ConfigServiceKeys::default(),
    )
    .await;
    assert!(
        !server
            .app
            .store
            .provider_media_allowed(None, MediaModelKind::Image)
            .await
            .unwrap()
    );
    assert!(
        !server
            .app
            .store
            .provider_media_allowed(Some(ServerServiceKey::Venice), MediaModelKind::Video)
            .await
            .unwrap()
    );
    drop(reloaded);

    let status = server
        .admin
        .call(&SetProviderMedia {
            service: None,
            kind: MediaModelKind::Image,
            allowed: true,
        })
        .await
        .unwrap();
    assert_eq!(status.openrouter_images, Some(true));
}

#[tokio::test]
async fn a_member_chats_on_their_own_grok_subscription() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;

    let start = StartProviderAuth {
        provider: ModelProviderAuth::Grok,
        redirect_uri: String::new(),
    };
    let started = sam.client.call(&start).await.unwrap();
    assert_eq!(started.user_code.as_deref(), Some("ABCD-1234"));

    // Not approved yet, then approved.
    let finish = FinishProviderAuth {
        provider: ModelProviderAuth::Grok,
        code: String::new(),
        state: started.state,
        client_id: None,
    };
    let waiting = sam.client.call(&finish).await.unwrap();
    assert_eq!(waiting.grok_connected, Some(false));
    let connected = sam.client.call(&finish).await.unwrap();
    assert_eq!(connected.grok_connected, Some(true));
    assert_eq!(connected.grok_email.as_deref(), Some("sam@example.com"));
    let admin = server.admin.call(&GetProviderAuth {}).await.unwrap();
    assert_eq!(
        admin.grok_connected,
        Some(false),
        "a sign-in is its owner's"
    );

    // Their unpicked chat runs on it, with their token and the CLI's headers.
    assert_eq!(chat(&sam.client).await, None);
    let asked = server.services.grok_asked.lock().unwrap().clone();
    assert!(!asked.is_empty());
    assert!(
        asked
            .iter()
            .all(|(token, marker)| token == "Bearer grok-access" && marker == "xai-grok-cli"),
        "{asked:?}"
    );

    // The saved sign-in opens again, as after a restart.
    let seat = Seat::Member(sam.id.clone());
    server.multi.set_grok(&seat, None, "");
    server.app.load_saved_plans().await.unwrap();
    assert_eq!(chat(&sam.client).await, None);

    let disconnect = DisconnectProviderAuth {
        provider: ModelProviderAuth::Grok,
    };
    let auth = sam.client.call(&disconnect).await.unwrap();
    assert_eq!(auth.grok_connected, Some(false));
    assert!(chat(&sam.client).await.is_some());
}
