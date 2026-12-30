//! Event listeners end to end: a mock of each source answers over TLS on loopback, and what it
//! says starts the listener's routine, once and only when the rules pick it. No real account or
//! service is reached.

use async_trait::async_trait;
use bytes::Bytes;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider, Role,
    StreamEvent,
};
use futures::{SinkExt, StreamExt, stream};
use http_body_util::{BodyExt, StreamBody, combinators::BoxBody};
use hyper::{
    Request, Response, StatusCode,
    body::{Frame, Incoming},
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use iroh::SecretKey;
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use rumqttc::{
    Codec, ConnAck, ConnectReturnCode, Packet, Publish, QoS, SubAck, SubscribeReasonCode,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use secrecy::SecretString;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    convert::Infallible,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};
use thingy_server::{
    account::{credentials::CredentialKey, user::User},
    agent::models::ModelChoices,
    api::http,
    app::{Answer, App, Draws, Message, ServerTools},
    protocol::{
        ApiError, ApprovalDecision, DeviceKind, ListListeners, ListenerInfo, ListenerState,
        ListenerWatch, WatchListener, client::Client,
    },
    push::Pulse,
    routines::{events, listeners},
    store::{
        CreateRun, ListenerRow, NewListener, RecentEvent, SecretChange, SignIn, StoredBody, TestDb,
        UpdateListener,
    },
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::{sleep, timeout},
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message as WsFrame};
use tokio_util::codec::Framed;
use uuid::Uuid;

const EMAIL: &str = "sentinel-owner@example.test";
const PASSWORD: &str = "sentinel-password-0123";
const TOKEN: &str = "sentinel-token";
const LATITUDE: &str = "41.987654";
const API: &str = "graph.tractive.com";
const CHANNEL: &str = "channel.tractive.com";
const STREAM: &str = "stream.example.test";

/// What a chat message says for the model to make its next call.
const USE_TOOL: &str = "Use the tool";

/// Everything logged by this test's process, which nextest gives each test.
static LOGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Recorder;

impl log::Log for Recorder {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Debug
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            let line = format!("{} {}", record.target(), record.args());
            LOGGED.lock().unwrap().push(line);
        }
    }
    fn flush(&self) {}
}

/// Asserts that no log line holds a secret, a token or a position.
fn assert_logs_are_clean() {
    let logged = LOGGED.lock().unwrap();
    assert!(
        logged
            .iter()
            .any(|line| line.contains("listeners: connected")),
        "the log is recorded"
    );

    for private in [EMAIL, PASSWORD, TOKEN, LATITUDE] {
        let leak = logged.iter().find(|line| line.contains(private));
        assert_eq!(leak, None, "{private} is logged");
    }
}

/// Keeps the routine tasks it is asked to do, and any triage it should never be asked for.
#[derive(Default)]
struct Brain {
    tasks: Mutex<Vec<String>>,
    triages: Mutex<usize>,
    /// The tool to call when next asked to, and the id of that call.
    tool: Mutex<Option<(String, Value)>>,
    called: Mutex<String>,
}

#[async_trait]
impl LlmProvider for Brain {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        if request.messages[0].content.starts_with("You triage events") {
            *self.triages.lock().unwrap() += 1;
        }

        let asked = request
            .messages
            .iter()
            .rfind(|message| message.role == Role::User)
            .map(|message| message.content.clone())
            .unwrap_or_default();
        let task = asked.contains("Tell me about the dog") && !request.tools.is_empty();

        if task {
            self.tasks.lock().unwrap().push(asked.clone());
        }

        let tool = (asked.contains(USE_TOOL) && !request.tools.is_empty())
            .then(|| self.tool.lock().unwrap().take())
            .flatten();

        if let Some((name, args)) = tool {
            let id = Uuid::new_v4().to_string();
            *self.called.lock().unwrap() = id.clone();
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ToolCallStart { index: 0, id, name });
                yield Ok(StreamEvent::ToolCallDelta { index: 0, arguments: args.to_string() });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
            });
        }

        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta("Done.".into()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

type Body = BoxBody<Bytes, Infallible>;

/// A certificate for every host the mocks answer as.
struct Tls {
    acceptor: TlsAcceptor,
    root: CertificateDer<'static>,
}

impl Tls {
    fn new() -> Self {
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap();
        let key = KeyPair::generate().unwrap();
        let names = [API, CHANNEL, STREAM].map(str::to_owned);
        let cert = CertificateParams::new(names)
            .unwrap()
            .signed_by(&key, &ca)
            .unwrap();
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
        let provider = Arc::new(thingy_proto::https::crypto_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.der().clone()], key)
            .unwrap();
        Self {
            acceptor: TlsAcceptor::from(Arc::new(config)),
            root: ca.der().clone(),
        }
    }

    /// A port whose connections come out of the receiver.
    async fn listen(&self) -> (SocketAddr, mpsc::UnboundedReceiver<TlsStream<TcpStream>>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let acceptor = self.acceptor.clone();
        let (accepted, connections) = mpsc::unbounded_channel();

        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                if let Ok(tls) = acceptor.accept(tcp).await {
                    let _ = accepted.send(tls);
                }
            }
        });
        (addr, connections)
    }
}

/// A request that got a response that stays open.
struct Open {
    headers: hyper::HeaderMap,
    uri: String,
    body: mpsc::Sender<String>,
}

impl Open {
    async fn say(&self, message: Value) {
        self.raw(format!("{message}\n")).await;
    }

    async fn raw(&self, text: String) {
        self.body.send(text).await.expect("the listener reads");
    }

    fn header(&self, name: &str) -> &str {
        self.headers[name].to_str().unwrap()
    }
}

/// What the HTTP mock does next, besides opening a stream.
#[derive(Default)]
struct Plan {
    /// Statuses for the coming stream requests; a stream opens once they run out.
    refusals: VecDeque<StatusCode>,
    /// The status of every sign-in, when not a token.
    sign_in: Option<StatusCode>,
    /// How long a token lasts.
    life: Duration,
    /// The bodies of the sign-ins so far.
    signed_in: Vec<Value>,
    /// All requests so far.
    requests: usize,
}

struct Http {
    addr: SocketAddr,
    plan: Arc<Mutex<Plan>>,
    opened: mpsc::UnboundedReceiver<Open>,
}

impl Http {
    async fn new(tls: &Tls) -> Self {
        let (addr, mut connections) = tls.listen().await;
        let plan = Arc::new(Mutex::new(Plan {
            life: Duration::from_secs(24 * 60 * 60),
            ..Plan::default()
        }));
        let (sender, opened) = mpsc::unbounded_channel();
        let kept = plan.clone();

        tokio::spawn(async move {
            while let Some(stream) = connections.recv().await {
                let (plan, sender) = (kept.clone(), sender.clone());
                let service = service_fn(move |request| {
                    let (plan, sender) = (plan.clone(), sender.clone());
                    async move { Ok::<_, Infallible>(answer(request, &plan, &sender).await) }
                });

                tokio::spawn(async move {
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Self { addr, plan, opened }
    }

    async fn next(&mut self) -> Open {
        soon("a stream opens", self.opened.recv()).await.unwrap()
    }

    fn plan(&self) -> std::sync::MutexGuard<'_, Plan> {
        self.plan.lock().unwrap()
    }
}

async fn answer(
    request: Request<Incoming>,
    plan: &Mutex<Plan>,
    opened: &mpsc::UnboundedSender<Open>,
) -> Response<Body> {
    let (parts, body) = request.into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    let mut plan = plan.lock().unwrap();
    plan.requests += 1;

    if parts.uri.path() == "/4/auth/token" {
        plan.signed_in.push(serde_json::from_slice(&body).unwrap());

        if let Some(status) = plan.sign_in {
            return whole(status, "sentinel-token refused");
        }

        let ends = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            + plan.life;
        let token = json!({
            "user_id": "owner-1",
            "client_id": "client",
            "access_token": format!("{TOKEN}-{}", plan.signed_in.len()),
            "expires_at": ends.as_secs(),
        });
        return whole(StatusCode::OK, &token.to_string());
    }

    if let Some(status) = plan.refusals.pop_front() {
        let mut response = whole(status, "no");
        let elsewhere = format!("https://{API}/moved").parse().unwrap();
        response.headers_mut().insert("location", elsewhere);
        return response;
    }

    let (body, lines) = mpsc::channel(256);
    let _ = opened.send(Open {
        headers: parts.headers,
        uri: parts.uri.to_string(),
        body,
    });
    let frames = stream::unfold(lines, |mut lines| async move {
        let line = lines.recv().await?;
        Some((Ok(Frame::data(Bytes::from(line))), lines))
    });
    Response::new(BodyExt::boxed(StreamBody::new(frames)))
}

fn whole(status: StatusCode, text: &str) -> Response<Body> {
    let mut response = Response::new(http_body_util::Full::from(text.to_owned()).boxed());
    *response.status_mut() = status;
    response
}

/// Waits for `future`, which the mocks and the server are quick to end.
async fn soon<F: Future>(what: &str, future: F) -> F::Output {
    timeout(Duration::from_secs(4), future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

/// Polls `check`, since neither the store nor a status tells when it changes.
async fn until<F: AsyncFnMut() -> bool>(what: &str, mut check: F) {
    soon(what, async {
        while !check().await {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

struct Harness {
    db: TestDb,
    key: SecretKey,
    app: Arc<App>,
    alice: Arc<User>,
    brain: Arc<Brain>,
    settings: listeners::Settings,
}

impl Harness {
    async fn new(tls: &Tls, pins: &[(&str, SocketAddr)]) -> Self {
        if log::set_logger(&Recorder).is_ok() {
            log::set_max_level(log::LevelFilter::Debug);
        }

        let settings = listeners::Settings {
            first_retry: Duration::from_millis(10),
            max_retry: Duration::from_millis(50),
            check_every: Duration::from_millis(50),
            extra_roots: vec![tls.root.clone()],
            pins: pins
                .iter()
                .map(|(host, addr)| ((*host).to_owned(), *addr))
                .collect(),
            ..listeners::Settings::default()
        };
        let db = TestDb::new().await.unwrap();
        let key = SecretKey::generate();
        let brain = Arc::new(Brain::default());
        let (app, alice) = start(&db, &key, &brain, &settings).await;

        Self {
            db,
            key,
            app,
            alice,
            brain,
            settings,
        }
    }

    /// A mock Tractive account, with its secrets saved for its hosts.
    async fn tractive(tls: &Tls, http: &Http) -> Self {
        let h = Self::new(
            tls,
            &[(API, http.addr), (CHANNEL, http.addr), (STREAM, http.addr)],
        )
        .await;
        h.secret("TRACTIVE_EMAIL", EMAIL, &["*.tractive.com"]).await;
        h.secret("TRACTIVE_PASSWORD", PASSWORD, &[API, CHANNEL])
            .await;
        h
    }

    /// Stops the server and starts another on the same database.
    async fn restart(&mut self) {
        self.app.shutdown().await;
        (self.app, self.alice) = start(&self.db, &self.key, &self.brain, &self.settings).await;
    }

    async fn secret(&self, name: &str, value: &str, hosts: &[&str]) {
        let hosts: Vec<_> = hosts.iter().map(|host| host.parse().unwrap()).collect();
        self.alice
            .add_secret(
                &self.app.credential_key,
                &name.parse().unwrap(),
                &SecretString::from(value),
                &hosts,
            )
            .await
            .unwrap()
            .expect("a new secret");
    }

    /// Another account on the same database.
    async fn bob(&self) -> Arc<User> {
        let store = self.db.store().await.unwrap();
        let signed_in = store.sign_in(&SecretKey::generate().public()).await;
        let SignIn::Account { account, .. } = signed_in.unwrap() else {
            panic!("a new key is never revoked");
        };
        self.app.user_for(&account)
    }

    /// Saves a listener with a routine of its own, as the agent's tools do.
    async fn listener(&self, source: Value, rules: Value, enabled: bool) -> Uuid {
        let routine = self
            .alice
            .create_cron("Dog", "event:listeners", "Tell me about the dog")
            .await
            .unwrap();
        let id = self
            .alice
            .create_listener(NewListener {
                name: "Dog tracker",
                source: &serde_json::from_value(source).unwrap(),
                rules: &serde_json::from_value(rules).unwrap(),
                routine_id: routine.parse().unwrap(),
                enabled,
                wakes_per_hour: 6,
            })
            .await
            .unwrap();
        self.app.listeners.refresh();
        id
    }

    async fn turn(&self, id: Uuid, on: bool) {
        let change = UpdateListener {
            enabled: Some(on),
            ..UpdateListener::default()
        };
        assert!(self.alice.update_listener(id, change).await.unwrap());
        self.app.listeners.refresh();
    }

    async fn row(&self, id: Uuid) -> ListenerRow {
        let rows = self.alice.listeners().await.unwrap();
        rows.into_iter().find(|row| row.id == id).unwrap()
    }

    async fn status(&self, id: Uuid, what: &str) {
        until(what, async || {
            let status = self.app.listeners.status(id);
            status.is_some_and(|status| status.to_string().contains(what))
        })
        .await;
    }

    async fn events(&self) -> Vec<RecentEvent> {
        let since = chrono::Utc::now() - chrono::Duration::hours(1);
        self.alice.recent_events(since, 50).await.unwrap()
    }

    /// Waits for `count` stored events and their summaries, oldest first.
    async fn heard(&self, count: usize) -> Vec<String> {
        until(&format!("{count} events"), async || {
            self.events().await.len() >= count
        })
        .await;
        let mut events = self.events().await;
        events.sort_by_key(|recent| recent.event.id);
        events
            .into_iter()
            .map(|recent| recent.event.summary)
            .collect()
    }

    /// Sends `message` in `chat` and waits for its run to end.
    async fn chat(&self, message: Message) {
        let CreateRun::Created(run) = self.app.submit(&self.alice, message).await.unwrap() else {
            panic!("the run was not created");
        };
        until("the run ends", async || {
            self.app.live(&run.id).await.is_none()
        })
        .await;
    }

    /// What `chat` holds.
    async fn shown(&self, chat: Uuid) -> Vec<StoredBody> {
        let shown = self.alice.session_messages(chat).await.unwrap().unwrap();
        shown.into_iter().map(|message| message.body).collect()
    }

    /// Has the model call `tool` in `chat`, and returns what the chat holds then.
    async fn ask(&self, chat: Uuid, tool: &str, args: Value) -> Vec<StoredBody> {
        *self.brain.tool.lock().unwrap() = Some((tool.to_owned(), args));
        self.chat(typed(chat, USE_TOOL)).await;
        self.shown(chat).await
    }

    /// Allows the call the model made last in `chat`.
    async fn allow(&self, chat: Uuid) {
        let call_id = self.brain.called.lock().unwrap().clone();
        let answer = Answer {
            card: call_id.clone(),
            call_id,
            decision: ApprovalDecision::Allow {},
            for_session: false,
        };
        self.chat(Message {
            answer: Some(answer),
            ..typed(chat, "")
        })
        .await;
    }

    /// Waits until a routine run read `text`, and returns all the tasks so far.
    async fn told(&self, text: &str) -> Vec<String> {
        until(&format!("a routine reads {text}"), async || {
            let tasks = self.brain.tasks.lock().unwrap();
            tasks.iter().any(|task| task.contains(text))
        })
        .await;
        self.brain.tasks.lock().unwrap().clone()
    }
}

async fn start(
    db: &TestDb,
    key: &SecretKey,
    brain: &Arc<Brain>,
    settings: &listeners::Settings,
) -> (Arc<App>, Arc<User>) {
    let models = ModelChoices::resolve(&**brain, "openai:test".parse().unwrap(), Vec::new()).await;
    let app = App::new(
        db.store().await.unwrap(),
        brain.clone(),
        AgentLlmConfig::new("openai:test".parse().unwrap()),
        ServerTools {
            credential_key: Some(CredentialKey::derive(key)),
            ..ServerTools::default()
        },
        models,
    );
    let alice = app.sign_in(&key.public()).await.unwrap().unwrap().user;
    events::start(
        &app,
        events::Settings {
            // Mail waits long, and has no triage left: nothing a listener hears depends on either.
            batch_window: Duration::from_secs(60 * 60),
            limits: events::Limits {
                wakes_per_hour: 0,
                triages_per_hour: 0,
            },
            listener_window: Duration::ZERO,
            tick: Duration::from_millis(20),
            sweep_every: Duration::from_millis(100),
            poll: false,
            ..events::Settings::default()
        },
    );
    listeners::start(&app, settings.clone()).unwrap();
    (app, alice)
}

fn tractive() -> Value {
    json!({"tractive": {
        "email_secret": "TRACTIVE_EMAIL",
        "password_secret": "TRACTIVE_PASSWORD",
        "signals": ["low_battery", "charging", "tracker_state", "power_saving_zone"]
    }})
}

/// A status as the channel sends it, with a position, in the fields aiotractive 2.1.2 reads.
fn tracker(battery: u32, charging: &str, state: &str) -> Value {
    json!({
        "message": "tracker_status",
        "tracker_id": "TRACKER1",
        "tracker_state": state,
        "charging_state": charging,
        "hardware": {"battery_level": battery, "power_saving_zone_id": null},
        "position": {"latlong": [LATITUDE.parse::<f64>().unwrap(), 2.123456], "accuracy": 8}
    })
}

#[tokio::test]
async fn a_tracker_starts_its_routine_once_for_each_change() {
    let tls = Tls::new();
    let mut http = Http::new(&tls).await;
    let h = Harness::tractive(&tls, &http).await;
    let id = h.listener(tractive(), json!({}), true).await;

    let open = http.next().await;
    assert_eq!(open.uri, "/3/channel");
    assert_eq!(open.header("authorization"), format!("Bearer {TOKEN}-1"));
    assert_eq!(open.header("x-tractive-user"), "owner-1");
    assert_eq!(
        http.plan().signed_in,
        [json!({"platform_email": EMAIL, "platform_token": PASSWORD, "grant_type": "tractive"})]
    );

    // How things are at first is no news, and neither is a move, a repeat or a sign of life.
    open.say(json!({"message": "handshake"})).await;
    open.say(tracker(80, "NOT_CHARGING", "OPERATIONAL")).await;
    open.say(json!({"message": "keep-alive"})).await;
    open.raw("not json\n".into()).await;
    open.say(tracker(79, "NOT_CHARGING", "OPERATIONAL")).await;
    open.say(tracker(18, "NOT_CHARGING", "OPERATIONAL")).await;
    open.say(tracker(18, "NOT_CHARGING", "OPERATIONAL")).await;

    let low = "Dog tracker: Tracker TRACKER1: the battery is low, at 18%";
    assert_eq!(h.heard(1).await, [low]);
    let tasks = h.told(low).await;
    assert!(!tasks[0].contains(LATITUDE), "{}", tasks[0]);

    // The channel often closes; what it repeats after that is no news either.
    drop(open);
    let open = http.next().await;
    assert_eq!(http.plan().signed_in.len(), 1, "the token is kept");
    open.say(tracker(17, "NOT_CHARGING", "OPERATIONAL")).await;
    open.say(tracker(21, "CHARGING", "OPERATIONAL")).await;
    open.say(tracker(95, "NOT_CHARGING", "OPERATIONAL")).await;
    // Charging again is news again, though the same message came before.
    open.say(tracker(21, "CHARGING", "OPERATIONAL")).await;
    open.say(tracker(20, "CHARGING", "OPERATIONAL")).await;

    let heard = h.heard(5).await;
    assert_eq!(
        heard[1..],
        [
            "Dog tracker: Tracker TRACKER1: it is charging",
            "Dog tracker: Tracker TRACKER1: it is not charging any more",
            "Dog tracker: Tracker TRACKER1: it is charging",
            low.replace("18", "20").as_str(),
        ]
    );
    h.told("at 20%").await;
    assert_eq!(*h.brain.triages.lock().unwrap(), 0, "no model sorts them");
    assert!(h.row(id).await.last_event_at.is_some());
    assert_logs_are_clean();
}

#[tokio::test]
async fn a_restart_keeps_what_was_heard_and_goes_on() {
    let tls = Tls::new();
    let mut http = Http::new(&tls).await;
    let mut h = Harness::tractive(&tls, &http).await;
    let id = h.listener(tractive(), json!({}), true).await;
    let open = http.next().await;
    open.say(tracker(80, "NOT_CHARGING", "OPERATIONAL")).await;
    open.say(tracker(80, "CHARGING", "OPERATIONAL")).await;
    h.heard(1).await;
    // What it saw is saved just after the event.
    until("what it saw is saved", async || {
        h.row(id).await.last_event_at.is_some()
    })
    .await;

    let seen = h.row(id).await.seen;
    h.restart().await;
    soon("the old connection closes", open.body.closed()).await;
    assert_eq!(h.row(id).await.seen, seen);

    // The same state again is no news to the new server, and a change is.
    let open = http.next().await;
    assert_eq!(http.plan().signed_in.len(), 2, "no token is saved");
    open.say(tracker(80, "CHARGING", "OPERATIONAL")).await;
    open.say(tracker(80, "CHARGING", "NOT_REPORTING")).await;
    let heard = h.heard(2).await;
    assert_eq!(heard.len(), 2);
    assert!(
        heard[1].ends_with("its state is now not reporting"),
        "{heard:?}"
    );
    h.told("not reporting").await;
}

#[tokio::test]
async fn a_listener_connects_only_while_it_and_its_routine_are_on() {
    let tls = Tls::new();
    let mut http = Http::new(&tls).await;
    let h = Harness::tractive(&tls, &http).await;
    let id = h.listener(tractive(), json!({}), false).await;

    // A second one, on, shows that the settings were read while the first stayed closed.
    let other = h.listener(tractive(), json!({}), true).await;
    let open = http.next().await;
    assert!(h.app.listeners.status(id).is_none());
    assert_eq!(http.plan().signed_in.len(), 1);
    h.turn(other, false).await;
    soon("turning it off closes it", open.body.closed()).await;

    h.turn(id, true).await;
    let open = http.next().await;
    let routine = h.row(id).await.routine_id.to_string();
    assert_eq!(h.alice.toggle_cron(&routine).await.unwrap(), Some(false));
    soon("its routine's pause closes it", open.body.closed()).await;
    until("it is not open", async || {
        h.app.listeners.status(id).is_none()
    })
    .await;
    assert!(h.events().await.is_empty());

    // Nobody else sees it or changes it.
    let bob = h.bob().await;
    assert!(bob.listeners().await.unwrap().is_empty());
    let on = UpdateListener {
        enabled: Some(true),
        ..UpdateListener::default()
    };
    assert!(!bob.update_listener(other, on).await.unwrap());
    assert!(!bob.delete_listener(other).await.unwrap());
}

#[tokio::test]
async fn a_token_is_renewed_and_a_refused_sign_in_waits_for_the_user() {
    let tls = Tls::new();
    let mut http = Http::new(&tls).await;
    http.plan().life = Duration::from_secs(2);
    let h = Harness::tractive(&tls, &http).await;
    let id = h.listener(tractive(), json!({}), true).await;

    // A token is renewed at half its life, by closing the stream it opened.
    let open = http.next().await;
    http.plan().life = Duration::from_secs(24 * 60 * 60);
    soon("the token is renewed", open.body.closed()).await;
    let open = http.next().await;
    assert_eq!(open.header("authorization"), format!("Bearer {TOKEN}-2"));

    // One taken back early is renewed too, after a server error is waited out.
    http.plan().refusals = [StatusCode::SERVICE_UNAVAILABLE, StatusCode::UNAUTHORIZED].into();
    drop(open);
    let open = http.next().await;
    assert_eq!(open.header("authorization"), format!("Bearer {TOKEN}-3"));

    // A refused password is tried once, not again and again.
    {
        let mut plan = http.plan();
        plan.sign_in = Some(StatusCode::UNAUTHORIZED);
        plan.refusals = [StatusCode::UNAUTHORIZED].into();
    }
    drop(open);
    h.status(id, "refused the saved sign-in").await;
    let requests = http.plan().requests;
    // Another listener opens, so the settings were read again and nothing else was asked.
    let source = json!({"http": {"url": format!("https://{STREAM}/"), "format": "json_lines"}});
    h.listener(source, json!({}), true).await;
    let _other = http.next().await;
    assert_eq!(http.plan().requests, requests + 1);

    // A new password is tried at once.
    http.plan().sign_in = None;
    let change = SecretChange {
        hosts: None,
        value: Some(&SecretString::from("sentinel-password-4567")),
    };
    h.alice
        .update_secret(&h.app.credential_key, "TRACTIVE_PASSWORD", change)
        .await
        .unwrap()
        .unwrap();
    http.next().await;
    assert_logs_are_clean();
}

#[tokio::test]
async fn a_secret_goes_only_to_its_hosts_and_to_public_addresses() {
    let tls = Tls::new();
    let mut http = Http::new(&tls).await;
    let h = Harness::new(
        &tls,
        &[(API, http.addr), (CHANNEL, http.addr), (STREAM, http.addr)],
    )
    .await;
    h.secret("TRACTIVE_EMAIL", EMAIL, &["*.tractive.com"]).await;
    // Allowed where it signs in, but not where the token made from it goes.
    h.secret("TRACTIVE_PASSWORD", PASSWORD, &[API]).await;
    let id = h.listener(tractive(), json!({}), true).await;
    h.status(id, "TRACTIVE_PASSWORD is not allowed").await;
    assert_eq!(http.plan().requests, 0);

    // Allowing the host opens it, and taking the host away closes it.
    let hosts = |hosts: &[&str]| -> Vec<thingy_server::vault::HostPattern> {
        hosts.iter().map(|host| host.parse().unwrap()).collect()
    };
    let allow = async |hosts: Vec<_>| {
        let change = SecretChange {
            hosts: Some(&hosts),
            value: None,
        };
        h.alice
            .update_secret(&h.app.credential_key, "TRACTIVE_PASSWORD", change)
            .await
            .unwrap()
            .unwrap();
    };
    allow(hosts(&[API, CHANNEL])).await;
    let open = http.next().await;
    allow(hosts(&[API])).await;
    soon("the connection closes", open.body.closed()).await;
    h.status(id, "TRACTIVE_PASSWORD is not allowed").await;
    h.turn(id, false).await;

    // A redirect is not followed, so it cannot take the secret elsewhere.
    h.secret("STREAM_KEY", PASSWORD, &[STREAM]).await;
    let requests = http.plan().requests;
    http.plan().refusals = [StatusCode::TEMPORARY_REDIRECT].into();
    let source = json!({"http": {
        "url": format!("https://{STREAM}/events"),
        "format": "json_lines",
        "auth": {"query": {"name": "key", "secret": "STREAM_KEY"}}
    }});
    let id = h.listener(source, json!({}), true).await;
    let open = http.next().await;
    h.status(id, "connected since").await;
    assert_eq!(open.uri, format!("/events?key={PASSWORD}"));
    assert_eq!(
        http.plan().requests,
        requests + 2,
        "only the stream is asked"
    );

    // A name that leads inside the server's network is never connected to.
    let inside = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    inside.set_nonblocking(true).unwrap();
    let port = inside.local_addr().unwrap().port();
    let source = json!({"websocket": {"url": format!("wss://inside.localhost:{port}/")}});
    let id = h.listener(source, json!({}), true).await;
    h.status(id, "reconnecting").await;
    let reached = inside.accept().map_err(|error| error.kind());
    assert_eq!(
        reached.unwrap_err(),
        std::io::ErrorKind::WouldBlock,
        "a private address was reached"
    );
    assert_logs_are_clean();
}

#[cfg(unix)]
#[tokio::test]
async fn a_listener_signs_in_with_a_secret_from_1password() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let op = dir.path().join("op");
    let script = r#"#!/bin/sh
case "$1 $2" in
  "vault list") echo '[{"id":"v1","name":"Thingy"}]' ;;
  "item list") echo '[{"id":"i1","title":"Stream Key","vault":{"id":"v1"},"urls":[{"href":"https://stream.example.test"}],"updated_at":"2026-12-01T00:00:00Z"}]' ;;
  "item get") echo '{"fields":[{"id":"credential","type":"CONCEALED","label":"credential","value":"sentinel-password-0123"}]}' ;;
esac
"#;
    std::fs::write(&op, script).unwrap();
    std::fs::set_permissions(&op, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: nextest runs each test in a process of its own, and nothing else runs yet.
    unsafe {
        std::env::set_var("THINGY_OP_BIN", &op);
    }

    let tls = Tls::new();
    let mut http = Http::new(&tls).await;
    let h = Harness::new(&tls, &[(STREAM, http.addr)]).await;
    h.alice
        .set_onepassword(Some(SecretString::from("ops_token")))
        .await
        .unwrap();
    let source = json!({"http": {
        "url": format!("https://{STREAM}/"),
        "format": "json_lines",
        "auth": {"bearer": {"secret": "STREAM_KEY"}}
    }});
    h.listener(source, json!({}), true).await;
    let open = http.next().await;
    assert_eq!(open.header("authorization"), format!("Bearer {PASSWORD}"));
    open.say(json!({"key": PASSWORD})).await;
    let told = h.told("[SECRET]").await;
    assert!(!told[0].contains(PASSWORD));
    assert_logs_are_clean();
}

#[tokio::test]
async fn rules_pick_what_an_http_stream_says() {
    let tls = Tls::new();
    let mut http = Http::new(&tls).await;
    let h = Harness::new(&tls, &[(STREAM, http.addr)]).await;
    h.secret("STREAM_KEY", PASSWORD, &[STREAM]).await;
    let source = json!({"http": {
        "url": format!("https://{STREAM}/events"),
        "format": "server_sent_events",
        "auth": {"bearer": {"secret": "STREAM_KEY"}}
    }});
    let rules = json!({
        "filter": [
            {"field": "/kind", "op": "equals", "value": "door"},
            {"field": "/level", "op": "at_least", "value": 3}
        ],
        "id_field": "/id",
        "include": ["/state", "/note"]
    });
    h.listener(source, rules, true).await;
    let open = http.next().await;
    assert_eq!(open.header("authorization"), format!("Bearer {PASSWORD}"));
    assert_eq!(open.header("accept"), "text/event-stream");

    let event = |id: u32, kind: &str, level: u32| {
        // The server sends the key back, which nothing keeps.
        let data = json!({"id": id, "kind": kind, "level": level, "state": "open", "at": LATITUDE, "note": PASSWORD});
        format!(": still here\n\nid: 7\nevent: change\ndata: {data}\n\n")
    };
    open.raw(event(1, "window", 5)).await;
    open.raw(event(2, "door", 1)).await;
    open.raw(event(3, "door", 3)).await;
    open.raw(event(3, "door", 4)).await;
    // Longer than a message may be, which ends the connection and no more.
    open.raw(format!("data: {}\n", "x".repeat(300 * 1024)))
        .await;
    let open = http.next().await;
    open.raw(event(3, "door", 3)).await;
    open.raw(event(4, "door", 9)).await;

    assert_eq!(h.heard(2).await.len(), 2);
    let details: Vec<_> = h
        .events()
        .await
        .into_iter()
        .map(|recent| recent.event.detail.unwrap())
        .collect();
    assert_eq!(details, [r#"{"/note":"[SECRET]","/state":"open"}"#; 2]);
    assert_logs_are_clean();
}

#[tokio::test]
async fn a_websocket_starts_its_routine_and_reconnects() {
    let tls = Tls::new();
    let (addr, mut connections) = tls.listen().await;
    let h = Harness::new(&tls, &[(STREAM, addr)]).await;
    h.secret("STREAM_KEY", PASSWORD, &[STREAM]).await;
    let source = json!({"websocket": {
        "url": format!("wss://{STREAM}/live"),
        "auth": {"header": {"name": "x-api-key", "secret": "STREAM_KEY"}},
        "send": ["doors"]
    }});
    let rules = json!({"on_change": {"fields": ["/open"], "per": "/door"}});
    h.listener(source, rules, true).await;

    for (door, open) in [("front", true), ("back", false)] {
        let stream = soon("it connects", connections.recv()).await.unwrap();
        let mut key = None;
        let check = |request: &tokio_tungstenite::tungstenite::handshake::server::Request,
                     response| {
            key = request.headers().get("x-api-key").cloned();
            Ok(response)
        };
        let mut socket = tokio_tungstenite::accept_hdr_async(stream, check)
            .await
            .unwrap();
        assert_eq!(key.unwrap(), PASSWORD);
        let first = soon("it subscribes", socket.next()).await.unwrap().unwrap();
        assert_eq!(first, WsFrame::text("doors"));

        for open in [open, open, !open] {
            let message = json!({"door": door, "open": open}).to_string();
            socket.send(WsFrame::text(message)).await.unwrap();
        }

        h.told(&format!(r#"{{"door":"{door}","open":{}}}"#, !open))
            .await;
        socket.close(None).await.unwrap();
    }

    assert_eq!(h.events().await.len(), 2);
    assert_logs_are_clean();
}

/// The next WebSocket connection, once it sent `count` messages.
async fn socket(
    connections: &mut mpsc::UnboundedReceiver<TlsStream<TcpStream>>,
    count: usize,
) -> (WebSocketStream<TlsStream<TcpStream>>, Vec<Value>) {
    let stream = soon("it connects", connections.recv()).await.unwrap();
    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
    let mut sent = Vec::new();

    for _ in 0..count {
        let message = soon("it sends", socket.next()).await.unwrap().unwrap();
        sent.push(serde_json::from_str(message.to_text().unwrap()).unwrap());
    }

    (socket, sent)
}

#[tokio::test]
async fn a_json_rpc_subscription_signs_in_and_tells_its_errors() {
    let tls = Tls::new();
    let (addr, mut connections) = tls.listen().await;
    let h = Harness::new(&tls, &[(STREAM, addr)]).await;
    // Quotes in it must not end the text it is put in.
    let key = format!("{PASSWORD}\"\\,{{{{NOT_A_SECRET}}}}");
    h.secret("STREAM_KEY", &key, &[STREAM]).await;
    let source = json!({"websocket": {
        "url": format!("wss://{STREAM}/rpc"),
        "send": [
            r#"{"jsonrpc":"2.0","id":1,"method":"login","params":["{{STREAM_KEY}}"]}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"subscribe","params":["doors"]}"#
        ]
    }});
    let id = h.listener(source, json!({}), true).await;

    let (mut open, sent) = socket(&mut connections, 2).await;
    assert_eq!(sent[0]["params"], json!([key]));
    assert_eq!(sent[1]["method"], "subscribe");
    // The first reply to each request is no event, while a later message with its id is one.
    for message in [
        json!({"id": 1, "result": {"token": "new"}}),
        json!({"id": 2, "result": "sub-1"}),
        json!({"id": 2, "result": {"door": "front", "error": null, "key": key}}),
    ] {
        open.send(WsFrame::text(message.to_string())).await.unwrap();
    }
    let told = h.told("front").await;
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("[SECRET]") && !told[0].contains(PASSWORD));
    assert_eq!(h.events().await.len(), 1);
    open.close(None).await.unwrap();

    // A subscription that fails is tried again, and the error's words are not kept.
    let error = json!({"code": -32602, "message": LATITUDE});
    let (mut open, _) = socket(&mut connections, 2).await;
    let reply = json!({"id": 2, "error": error}).to_string();
    open.send(WsFrame::text(reply)).await.unwrap();
    let (mut open, _) = socket(&mut connections, 2).await;
    until("the error is logged", async || {
        let logged = LOGGED.lock().unwrap();
        logged
            .iter()
            .any(|line| line.contains("with an error (-32602), connecting again"))
    })
    .await;

    // A refused sign-in is not.
    let reply = json!({"id": 1, "error": error}).to_string();
    open.send(WsFrame::text(reply)).await.unwrap();
    h.status(id, "refused the saved sign-in").await;
    assert_eq!(h.events().await.len(), 1);
    assert_logs_are_clean();
}

#[tokio::test]
async fn the_agent_sets_up_a_listener_that_replies_in_its_chat() {
    let tls = Tls::new();
    let mut http = Http::new(&tls).await;
    let h = Harness::new(&tls, &[(STREAM, http.addr)]).await;
    let chat = Uuid::new_v4();
    let routine = json!({"topic": "listeners", "label": "Dog", "task": "Tell me about the dog"});
    h.ask(chat, "event_routine", routine).await;
    let routine = h.alice.list_crons().await.unwrap().remove(0);
    assert_eq!(routine.chat_id, Some(chat.to_string()));

    // Refused before it asks.
    let create = |url: &str, auth: Value| {
        json!({
            "name": " Door ",
            "routine": routine.id,
            "source": {"http": {"url": url, "format": "json_lines", "auth": auth}},
            "rules": {"on_change": {"fields": ["/door"]}}
        })
    };
    let url = format!("https://{STREAM}/a");
    let key = json!({"bearer": {"secret": "STREAM_KEY"}});
    h.secret("STREAM_KEY", PASSWORD, &["elsewhere.example.test"])
        .await;

    for (args, why) in [
        (create("http://127.0.0.1/", Value::Null), "https://"),
        (
            create("https://127.0.0.1/", Value::Null),
            "public host name",
        ),
        (create(&url, key), "not allowed for stream.example.test"),
    ] {
        let shown = h.ask(chat, "listener_create", args).await;
        let failed = format!("{:?}", shown[shown.len() - 2]);
        assert!(failed.contains(why), "{failed}");
    }

    let shown = h
        .ask(chat, "listener_create", create(&url, Value::Null))
        .await;
    assert!(matches!(shown.last(), Some(StoredBody::Approval { .. })));
    assert!(h.alice.listeners().await.unwrap().is_empty());
    h.allow(chat).await;
    let made = h.alice.listeners().await.unwrap().remove(0);
    assert_eq!((made.name.as_str(), made.enabled), ("Door", false));
    assert_eq!(http.plan().requests, 0, "it is made off");

    let on = json!({"id": made.id, "enabled": true});
    h.ask(chat, "listener_update", on).await;
    h.allow(chat).await;
    let open = http.next().await;
    let before = h.shown(chat).await.len();
    open.say(json!({"door": "back"})).await;
    open.say(json!({"door": "front"})).await;
    h.told("front").await;
    until("it replies in the chat", async || {
        let shown = h.shown(chat).await;
        shown.len() > before && matches!(shown.last(), Some(StoredBody::Assistant { .. }))
    })
    .await;

    h.ask(chat, "listener_delete", json!({"id": made.id})).await;
    assert_eq!(h.alice.listeners().await.unwrap().len(), 1);
    h.allow(chat).await;
    assert!(h.alice.listeners().await.unwrap().is_empty());
    soon("its connection closes", open.body.closed()).await;
    let routines = h.alice.list_crons().await.unwrap();
    assert_eq!(routines.len(), 1, "its routine stays");
    assert_logs_are_clean();
}

#[tokio::test]
async fn the_agent_changes_what_a_listener_connects_to_once_allowed() {
    let tls = Tls::new();
    let (addr, mut connections) = tls.listen().await;
    let h = Harness::new(&tls, &[(STREAM, addr)]).await;
    let url = format!("wss://{STREAM}/");
    let source = json!({"websocket": {"url": url, "send": [r#"{"old":true}"#]}});
    let id = h.listener(source, json!({}), true).await;
    let (mut old, sent) = socket(&mut connections, 1).await;
    assert_eq!(sent, [json!({"old": true})]);

    let change = json!({
        "id": id,
        "source": {"websocket": {"url": url, "send": [r#"{"key":"{{STREAM_KEY}}"}"#]}},
        "rules": {"filter": [{"field": "/door", "op": "equals", "value": "front"}]}
    });
    let chat = Uuid::new_v4();
    let ask = async || h.ask(chat, "listener_update", change.clone()).await;

    // Refused before it asks.
    let shown = ask().await;
    assert!(
        !shown
            .iter()
            .any(|body| matches!(body, StoredBody::Approval { .. }))
    );
    assert!(format!("{shown:?}").contains("no secret named STREAM_KEY"));
    h.secret("STREAM_KEY", PASSWORD, &[STREAM]).await;

    let shown = ask().await;
    let Some(StoredBody::Approval { approval, .. }) = shown.last() else {
        panic!("the chat ends on a card");
    };
    let fields: Vec<_> = approval
        .fields
        .iter()
        .map(|field| (field.label.as_str(), field.value.as_str()))
        .collect();
    assert_eq!(
        fields,
        [
            ("Listener", "Dog tracker"),
            (
                "Starts it for",
                r#"each new message when /door equals "front""#
            ),
            ("Connects to", format!("WebSocket at {STREAM}").as_str()),
            ("Uses the secrets", "STREAM_KEY"),
            ("Sends", r#"{"key":"{{STREAM_KEY}}"}"#),
        ]
    );
    assert!(connections.try_recv().is_err(), "nothing changed yet");

    h.allow(chat).await;
    soon("the old connection closes", async {
        while let Some(Ok(_)) = old.next().await {}
    })
    .await;
    let (mut open, sent) = socket(&mut connections, 1).await;
    assert_eq!(sent, [json!({"key": PASSWORD})]);

    for door in ["back", "front"] {
        let message = json!({"door": door}).to_string();
        open.send(WsFrame::text(message)).await.unwrap();
    }

    let told = h.told("front").await;
    assert!(!told[0].contains("back"), "{}", told[0]);
    assert_logs_are_clean();
}

#[tokio::test]
async fn a_message_naming_a_day_out_of_reach_still_gets_a_reply() {
    let h = Harness::new(&Tls::new(), &[]).await;

    for text in [
        "¿Qué hicimos hace 9999999999 días?",
        "What did we do 9223372036854775807 days ago?",
        "What did we do 100000000 days ago?",
        "What did we do -100000000 days ago?",
        "What did we do on -262143-01-01?",
        "What did we do 3 days ago?",
    ] {
        let chat = Uuid::new_v4();
        h.chat(typed(chat, text)).await;
        let shown = h.shown(chat).await;
        assert!(
            matches!(shown.last(), Some(StoredBody::Assistant { .. })),
            "{text}: {shown:?}"
        );
    }
}

fn typed(chat: Uuid, text: &str) -> Message {
    Message {
        mentions: Vec::new(),
        session_id: chat,
        request_id: Uuid::new_v4(),
        message: text.into(),
        bot_id: None,
        cron_id: None,
        scheduled: None,
        always_sent: false,
        woken: None,
        images: Vec::new(),
        files: Vec::new(),
        voice: None,
        spoken: false,
        screen: None,
        answer: None,
        model: None,
        thinking: None,
        origin: DeviceKind::Phone {},
        platform: None,
        draws: Draws::default(),
        handed: None,
        sight: None,
        resumed: false,
        untrusted: false,
        read_shared: false,
    }
}

#[tokio::test]
async fn an_mqtt_topic_starts_its_routine_and_a_refusal_waits() {
    let tls = Tls::new();
    let (addr, mut connections) = tls.listen().await;
    let h = Harness::new(&tls, &[(STREAM, addr)]).await;
    h.secret("BROKER_PASSWORD", PASSWORD, &[STREAM]).await;
    let source = json!({"mqtt": {
        "host": STREAM,
        "topic": "home/+/state",
        "login": {"username": "thingy", "password_secret": "BROKER_PASSWORD"}
    }});
    let rules =
        json!({"filter": [{"field": "/payload/state", "op": "not_equals", "value": "idle"}]});
    let id = h.listener(source, rules, true).await;

    for code in [ConnectReturnCode::Success, ConnectReturnCode::NotAuthorized] {
        let stream = soon("it connects", connections.recv()).await.unwrap();
        let codec = Codec {
            max_incoming_size: 4096,
            max_outgoing_size: 4096,
        };
        let mut broker = Framed::new(stream, codec);
        let Packet::Connect(connect) = soon("it signs in", broker.next()).await.unwrap().unwrap()
        else {
            panic!("the first packet signs in");
        };
        assert_eq!(connect.login.unwrap().password, PASSWORD);
        broker
            .send(Packet::ConnAck(ConnAck::new(code, false)))
            .await
            .unwrap();

        if code != ConnectReturnCode::Success {
            h.status(id, "refused the saved sign-in").await;
            break;
        }

        let Packet::Subscribe(subscribe) =
            soon("it subscribes", broker.next()).await.unwrap().unwrap()
        else {
            panic!("the second packet subscribes");
        };
        assert_eq!(subscribe.filters[0].path, "home/+/state");
        let granted = vec![SubscribeReasonCode::Success(QoS::AtLeastOnce)];
        broker
            .send(Packet::SubAck(SubAck::new(subscribe.pkid, granted)))
            .await
            .unwrap();

        for (pkid, state) in [(1, "idle"), (2, "washing"), (3, "washing")] {
            let payload = json!({"state": state}).to_string();
            let mut publish = Publish::new("home/kitchen/state", QoS::AtLeastOnce, payload);
            publish.pkid = pkid;
            broker.send(Packet::Publish(publish)).await.unwrap();
            let Packet::PubAck(ack) = soon("it confirms", broker.next()).await.unwrap().unwrap()
            else {
                panic!("a message is confirmed");
            };
            assert_eq!(ack.pkid, pkid);
        }

        h.told(r#""topic":"home/kitchen/state""#).await;
    }

    assert_eq!(h.events().await.len(), 1);
    assert_logs_are_clean();
}

/// Why the server refused a request, in its words.
fn refused<T: std::fmt::Debug>(answer: Result<T, impl std::fmt::Display>) -> String {
    answer.unwrap_err().to_string()
}

#[tokio::test]
async fn settings_show_how_a_listener_is_doing_and_what_it_hears() {
    let tls = Tls::new();
    let mut http = Http::new(&tls).await;
    let h = Harness::new(&tls, &[(STREAM, http.addr)]).await;
    let apps = http::Local::start(h.app.clone(), &SecretKey::generate(), Pulse::manual())
        .await
        .unwrap();
    let settings = Client::new(apps.url(), h.key.clone()).unwrap();
    let mut notices = h.app.notifications.subscribe();
    let state = async |wanted: ListenerState| -> ListenerInfo {
        let mut found = None;
        until(&format!("the listener is {wanted:?}"), async || {
            let listed = settings.call(&ListListeners {}).await.unwrap();
            found = listed.into_iter().find(|one| one.state == wanted);
            found.is_some()
        })
        .await;
        found.unwrap()
    };
    let source = json!({"http": {
        "url": format!("https://{STREAM}/a?home=1"),
        "format": "json_lines",
        "auth": {"bearer": {"secret": "STREAM_KEY"}}
    }});
    h.secret("STREAM_KEY", PASSWORD, &[STREAM]).await;
    let rules = json!({"on_change": {"fields": ["/open"]}});
    let id = h.listener(source, rules, true).await;
    let open = http.next().await;
    let shown = state(ListenerState::Connected).await;
    // The address may hold something private, so only its host is shown.
    assert_eq!(shown.source, format!("HTTP stream at {STREAM}"));
    assert_eq!(shown.starts_for, "a change of /open");
    assert!(shown.can_watch);

    // What it says is watched on a connection of its own, without its secret and without a trace.
    let watched = WatchListener { id: id.to_string() };
    let mut look = settings.stream(&watched).await.unwrap();
    let looked = http.next().await;
    let shown = soon("it connects", look.next()).await.unwrap();
    assert_eq!(shown, Some(ListenerWatch::Connected {}));
    looked.say(json!({"open": true, "key": PASSWORD})).await;
    looked.say(json!({"open": false})).await;
    let text = r#"{"key":"[SECRET]","open":true}"#.to_owned();
    let shown = soon("it is shown", look.next()).await.unwrap();
    assert_eq!(shown, Some(ListenerWatch::Message { text }));
    drop(look);
    soon("it closes with the app's look", looked.body.closed()).await;
    assert!(h.events().await.is_empty());

    // Neither a tracker nor another account's listener is.
    let bob = h.bob().await;
    let new = NewListener {
        name: "Theirs",
        source: &serde_json::from_value(tractive()).unwrap(),
        rules: &listeners::Rules::default(),
        routine_id: Uuid::new_v4(),
        enabled: false,
        wakes_per_hour: 6,
    };
    let theirs = bob.create_listener(new).await.unwrap();
    let pet = h.listener(tractive(), json!({}), false).await;
    let listed = settings.call(&ListListeners {}).await.unwrap();
    assert_eq!(listed.len(), 2);
    let shown = listed.iter().find(|one| one.id == pet.to_string()).unwrap();
    assert!(
        !shown.can_watch
            && shown
                .starts_for
                .starts_with("news of its low battery, charging")
    );

    for (id, why) in [
        (pet, "no preview".to_owned()),
        (theirs, ApiError::NotFound {}.to_string()),
    ] {
        let watched = WatchListener { id: id.to_string() };
        let answer = refused(settings.stream(&watched).await.unwrap().next().await);
        assert!(answer.contains(&why), "{answer}");
    }

    // A refused sign-in stops it, and the user is told.
    http.plan().refusals = [StatusCode::UNAUTHORIZED].into();
    drop(open);
    let stopped = state(ListenerState::NeedsUser).await;
    assert_eq!(stopped.why.unwrap(), "it refused the saved sign-in");
    let notice = soon("the user is told", async {
        loop {
            let notice = notices.recv().await.unwrap().notice;

            if notice.title == "Dog tracker stopped listening" {
                return notice;
            }
        }
    })
    .await;
    assert!(notice.body.contains("it refused the saved sign-in"));

    // Its routine's pause is told apart from its own.
    h.alice.toggle_cron(&stopped.routine_id).await.unwrap();
    state(ListenerState::RoutineOff).await;
    assert_logs_are_clean();
}

#[tokio::test]
async fn a_noisy_listener_waits_once_it_started_its_routine_as_often_as_it_may() {
    let tls = Tls::new();
    let mut http = Http::new(&tls).await;
    let h = Harness::new(&tls, &[(STREAM, http.addr)]).await;
    let source = json!({"http": {"url": format!("https://{STREAM}/"), "format": "json_lines"}});
    let id = h.listener(source, json!({}), true).await;
    let limit = async |wakes: i32| {
        let change = UpdateListener {
            wakes_per_hour: Some(wakes),
            ..UpdateListener::default()
        };
        assert!(h.alice.update_listener(id, change).await.unwrap());
        h.app.listeners.refresh();
    };
    limit(1).await;
    let mut open = http.next().await;

    // The new limit may open it again, which the first message shows by arriving.
    while timeout(Duration::from_millis(300), open.body.closed())
        .await
        .is_ok()
    {
        open = http.next().await;
    }

    open.say(json!({"n": "first"})).await;
    h.told("first").await;

    // Past the limit events wait, and each is kept.
    for n in 0..30 {
        open.say(json!({"n": format!("more-{n:02}")})).await;
    }

    until("the others wait", async || h.row(id).await.waiting == 30).await;
    let row = h.row(id).await;
    assert_eq!((row.wakes_used, row.wakes_per_hour), (1, 1));
    assert_eq!(h.brain.tasks.lock().unwrap().len(), 1);

    // Room for one more start takes all of them at once, the newest shown.
    limit(2).await;
    let tasks = h.told("more-29").await;
    assert_eq!(tasks.len(), 2);
    assert!(tasks[1].contains("5 earlier events are not shown"));
    assert!(tasks[1].contains("more-05") && !tasks[1].contains("more-04"));
    let row = h.row(id).await;
    assert_eq!((row.wakes_used, row.waiting), (2, 0));
}
