//! People the admin invites: their own accounts, what is shared with them, and losing access.

use async_trait::async_trait;
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider, Role,
    StreamEvent, TokenUsage,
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
        DeleteMemberData, FinishProviderAuth, GetCredits, GetFirecrawlIntegration, GetProviderAuth,
        GetServerKeys, GetServerPeople, GetUsageBreakdown, InviteDevice, InviteMember, JoinAccount,
        ListOwnerModelChoices, ListSessions, McpAuth, McpPlace, McpTransport, MeetingHeard,
        ModelProviderAuth, OpenRouterAuthSource, PeekInvite, RemoveMember, RunEvent, Say,
        SecretText, ServerPeople, ServerServiceKey, SetCompactionSettings, SetPublicUrl,
        SetServerKey, SetSharedUse, SharedUse, StartProviderAuth, TranscribeMeeting, UsageGroup,
        client::Client,
    },
    push::Pulse,
    store::{Seat, TestDb},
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

/// Where a picture was asked of, with which CLI marker and what.
type Drawn = (&'static str, String, serde_json::Value);

/// The APIs of the services chat runs on without OpenRouter: Venice with one model it
/// keeps private and one it passes on, Mistral, Z.ai and xAI. And xAI's, for Grok subscriptions.
#[derive(Clone, Default)]
struct Services {
    /// The completions asked of them.
    asked: Arc<Mutex<Vec<serde_json::Value>>>,
    /// The sign-in each Grok completion came with: its token and the CLI's marker.
    grok_asked: Arc<Mutex<Vec<(String, String)>>>,
    /// The searches on X asked of the Grok plan.
    searched: Arc<Mutex<Vec<serde_json::Value>>>,
    /// What `x_search` answered the chat model.
    found: Arc<Mutex<Vec<String>>>,
    /// The pictures asked of the Grok plan: where, and with what.
    drawn: Arc<Mutex<Vec<Drawn>>>,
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
        let searched = self.searched.clone();
        let found = self.found.clone();
        let grok_complete = post(
            move |headers: HeaderMap, Json(body): Json<serde_json::Value>| {
                let header = |name: &str| headers[name].to_str().unwrap().to_owned();
                grok_asked
                    .lock()
                    .unwrap()
                    .push((header("authorization"), header("x-xai-token-auth")));
                let events = grok_events(body, &searched, &found);
                std::future::ready(([("content-type", "text/event-stream")], events))
            },
        );
        let picture = |path: &'static str| {
            let drawn = self.drawn.clone();
            post(
                move |headers: HeaderMap, Json(body): Json<serde_json::Value>| {
                    let marker = headers["x-xai-token-auth"].to_str().unwrap().to_owned();
                    drawn.lock().unwrap().push((path, marker, body));
                    std::future::ready(Json(serde_json::json!({ "data": [{ "b64_json": DOT }] })))
                },
            )
        };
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
            .route("/grok/v1/images/generations", picture("generations"))
            .route("/grok/v1/images/edits", picture("edits"))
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

/// The Grok plan's answer: a search on X when that is what is asked for, and a chat turn
/// that, asked about X, finds the deferred `x_search` and then calls it.
fn grok_events(
    body: serde_json::Value,
    searched: &Mutex<Vec<serde_json::Value>>,
    found: &Mutex<Vec<String>>,
) -> String {
    let event = |event: serde_json::Value| format!("data: {event}\n\n");
    let completed =
        event(serde_json::json!({ "type": "response.completed", "response": { "output": [] } }));

    if body["tools"][0]["type"] == "x_search" {
        searched.lock().unwrap().push(body);
        let item = serde_json::json!({ "type": "message", "content": [{
            "type": "output_text",
            "text": "They launched it.",
            "annotations": [{ "type": "url_citation", "url": "https://x.com/i/status/1" }],
        }]});
        let done = serde_json::json!({
            "type": "response.output_item.done", "output_index": 0, "item": item,
        });
        return event(done) + &completed;
    }

    let input = body["input"].as_array().unwrap();
    let outputs: Vec<_> = input
        .iter()
        .filter(|item| item["type"] == "function_call_output")
        .collect();
    let offered = |name: &str| {
        body["tools"]
            .as_array()
            .is_some_and(|tools| tools.iter().any(|tool| tool["name"] == name))
    };
    let asked = body["input"].to_string().contains("what does X say");

    let pictured = offered("image_gen") && outputs.is_empty();
    let said = body["input"].to_string();

    if pictured && said.contains("draw a dot") {
        let arguments = r#"{"prompt":"a dot","model":"grok:grok-imagine-image-2.0"}"#;
        return called("image_gen", arguments) + &completed;
    }

    if pictured && said.contains("make it blue") {
        let arguments =
            r#"{"prompt":"blue","model":"grok:grok-imagine-image-2.0","images":[{"attached":1}]}"#;
        return called("image_gen", arguments) + &completed;
    }

    match outputs.as_slice() {
        // Deferred: its schema is not sent until a search finds it.
        [] if asked && offered("tool_search") && !offered("x_search") => {
            return called("tool_search", r#"{"query":"x_search"}"#) + &completed;
        }
        [_] if offered("x_search") => {
            let arguments = r#"{"query":"the launch","handles":["@example"]}"#;
            return called("x_search", arguments) + &completed;
        }
        [_, output] => found.lock().unwrap().push(output["output"].to_string()),
        _ => {}
    }

    let hello = serde_json::json!({ "type": "response.output_text.delta", "delta": "Hello." });
    event(hello) + &completed
}

/// A PNG of one pixel.
const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// The events of a reply that calls `name`.
fn called(name: &str, arguments: &str) -> String {
    let event = |event: serde_json::Value| format!("data: {event}\n\n");
    let call = serde_json::json!({
        "type": "function_call", "call_id": format!("call-{name}"), "name": name,
    });
    let added = serde_json::json!({
        "type": "response.output_item.added", "output_index": 0, "item": call,
    });
    let delta = serde_json::json!({
        "type": "response.function_call_arguments.delta", "output_index": 0, "delta": arguments,
    });
    let mut item = call;
    item["arguments"] = arguments.into();
    let done = serde_json::json!({
        "type": "response.output_item.done", "output_index": 0, "item": item,
    });

    event(added) + &event(delta) + &event(done)
}

struct Server {
    _multi: Arc<MultiProvider>,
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
            _multi: multi,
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
    send(client, session_id, message, Vec::new(), pick).await
}

async fn say_showing(
    client: &Client,
    message: &str,
    images: Vec<String>,
    pick: ChatPick,
) -> Option<String> {
    send(client, Uuid::new_v4(), message, images, pick).await
}

async fn send(
    client: &Client,
    session_id: Uuid,
    message: &str,
    images: Vec<String>,
    pick: ChatPick,
) -> Option<String> {
    let chat = Chat {
        mentions: Vec::new(),
        browser: true,
        trips: false,
        session_id,
        request_id: Uuid::new_v4(),
        message: message.into(),
        images,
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

#[tokio::test]
async fn invitations_make_separate_accounts_that_only_the_admin_manages() {
    {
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

    {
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
async fn a_member_reaches_nothing_of_the_server() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;

    {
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

    {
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

    {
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
async fn a_connected_grok_plan_searches_x_and_draws_for_its_own_person_only() {
    let server = Server::new().await;
    let sam = server.join("Sam").await;
    server.share(SharedUse::ChatModels, true).await;

    let start = StartProviderAuth {
        provider: ModelProviderAuth::Grok,
        redirect_uri: String::new(),
    };
    let started = server.admin.call(&start).await.unwrap();
    let finish = FinishProviderAuth {
        provider: ModelProviderAuth::Grok,
        code: String::new(),
        state: started.state,
        client_id: None,
    };
    // The first ask finds the sign-in not yet approved.
    server.admin.call(&finish).await.unwrap();
    server.admin.call(&finish).await.unwrap();

    let picked = || ChatPick {
        model: Some("grok:grok-test".into()),
        ..ChatPick::default()
    };
    let chat_id = Uuid::new_v4();
    let failed = say_with(&server.admin, chat_id, "what does X say", picked()).await;
    assert_eq!(failed, None);

    let searched = server.services.searched.lock().unwrap().clone();
    assert_eq!(searched.len(), 1, "{searched:?}");
    assert_eq!(searched[0]["input"][0]["content"], "the launch");
    assert_eq!(
        searched[0]["tools"][0]["allowed_x_handles"],
        serde_json::json!(["example"])
    );
    let found = server.services.found.lock().unwrap().join("\n");
    assert!(found.contains("They launched it."), "{found}");
    assert!(found.contains("https://x.com/i/status/1"), "{found}");

    // A chat on another model has the tool too, and another person's chat does not.
    assert_eq!(chat(&server.admin).await, None);
    assert!(server.openrouter.offered(&server.admin_id, "x_search"));
    assert_eq!(chat(&sam.client).await, None);
    assert!(!server.openrouter.offered(&sam.id, "x_search"));

    // Pictures run on the plan too: a new one, and an edit of an attached one.
    assert_eq!(
        say_with(&server.admin, Uuid::new_v4(), "draw a dot", picked()).await,
        None
    );
    let attached = format!("data:image/png;base64,{DOT}");
    assert_eq!(
        say_showing(&server.admin, "make it blue", vec![attached], picked()).await,
        None
    );

    let drawn = server.services.drawn.lock().unwrap().clone();
    let paths: Vec<_> = drawn.iter().map(|(path, ..)| *path).collect();
    assert_eq!(paths, ["generations", "edits"]);
    assert!(drawn.iter().all(|(_, marker, _)| marker == "xai-grok-cli"));
    assert_eq!(drawn[0].2["model"], "grok-imagine-image-2.0");
    let source = drawn[1].2["image"]["url"].as_str().unwrap();
    assert!(source.starts_with("data:image/"), "{source}");

    // Only the person with the plan sees its picture models.
    let shown = |models: thingy_server::protocol::OwnerModelChoices| {
        let id = "grok:grok-imagine-image-2.0";
        models.media_models.iter().any(|model| model.id == id)
    };
    assert!(shown(
        server.admin.call(&ListOwnerModelChoices {}).await.unwrap()
    ));
    assert!(!shown(
        sam.client.call(&ListOwnerModelChoices {}).await.unwrap()
    ));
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

    // The usage of a time range leaves out the calls after it.
    let mut asked = GetUsageBreakdown {
        starts: vec![0],
        by: UsageGroup::Model,
        agent: None,
        model: None,
        until: None,
    };
    assert!(!server.admin.call(&asked).await.unwrap().rows.is_empty());
    asked.model = Some("vendor/model".into());
    assert!(!server.admin.call(&asked).await.unwrap().rows.is_empty());
    asked.until = Some(1);
    let before_them = server.admin.call(&asked).await.unwrap();
    assert!(before_them.rows.is_empty() && before_them.models.is_empty());
    assert_eq!(before_them.until, Some(1));
}
