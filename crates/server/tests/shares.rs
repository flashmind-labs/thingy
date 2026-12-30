//! Sharing a chat, end to end: an app previews, makes, lists and cancels a
//! share over HTTP, and the server keeps only the chat's text. `peers` has the
//! tests with two servers, `added` those of a copy that became a chat,
//! `asks` those of what the assistant may keep from such a chat, `commands` those
//! of what it may do there, or on an event from outside, `addresses` those of what
//! it may open there, `listeners` those of the event streams it may keep open, `links`
//! those of what a link starts with and the page behind it, `members` those of a server
//! with more people, and `cards` those of what a
//! card says, and what a yes to it covers.

#[path = "shares/added.rs"]
mod added;
#[path = "shares/addresses.rs"]
mod addresses;
#[path = "shares/asks.rs"]
mod asks;
#[path = "shares/cards.rs"]
mod cards;
#[path = "shares/commands.rs"]
mod commands;
#[path = "shares/links.rs"]
mod links;
#[path = "shares/listeners.rs"]
mod listeners;
#[path = "shares/members.rs"]
mod members;
#[path = "shares/peers.rs"]
mod peers;

use async_trait::async_trait;
use chrono::{TimeDelta, Utc};
use flashmind::{
    core::Conversation,
    types::{
        AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider,
        Role, StreamEvent, TokenUsage,
    },
};
use futures::future::join_all;
use html5ever::tokenizer::{
    BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use iroh::{Endpoint, EndpointId, SecretKey, address_lookup::memory::MemoryLookup};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, html};
use std::{
    cell::Cell,
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};
use thingy_server::{
    account::{credentials::CredentialKey, instance::InstanceConfig, user::User},
    agent::models::ModelChoices,
    api::http,
    app::{App, ServerTools, ShareTimes, Sharing},
    browser::BrowserHost,
    protocol::{
        ApiError, Approval, CancelShare, Chat, CopyDigest, DeleteSession, GetSessionMemories,
        ListShares, MakeShare, MemorySource, OpenShare, PreviewShare, RenameSession, SecretText,
        ShareAddress, SharePreview, ShareSecret, ShareState, ShareTicket, SharedCopy, Speaker,
        Upload, client::Client,
    },
    push::Pulse,
    store::{CreateRun, Fact, FinishedTurn, RunStatus, Step, StepBody, TestDb, TurnRecord},
};
use tokio::{sync::watch, time::timeout};
use uuid::Uuid;

/// A reply with an interactive block, which must not travel.
const CARD_REPLY: &str = "Here:\n\n```openui\nroot = Stack([picks])\npicks = Cards([a])\n\
    a = PlaceCard(\"Cafe\", \"https://cafe.example\", {address: \"Main Street 5\"})\n```\n\nEnjoy.";
const NOTE: &str = "[Interactive card, not shared]";

/// Put after a `<`, it makes it text: no HTML tag starts with it.
const WJ: &str = "\u{2060}";

/// Finds a `code` element the desktop draws as a card.
#[derive(Default)]
struct Cards(Cell<bool>);

impl TokenSink for Cards {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        if let Token::TagToken(tag) = token
            && tag.kind == TagKind::StartTag
            && &*tag.name == "code"
            && tag.attrs.iter().any(|attr| {
                &*attr.name.local == "class"
                    && attr
                        .value
                        .split_ascii_whitespace()
                        .any(|class| class.starts_with("language-openui"))
            })
        {
            self.0.set(true);
        }

        TokenSinkResult::Continue
    }
}

/// Whether the desktop would draw a card in `markdown`: it renders fences and
/// raw HTML to a page, as `apps/desktop/core/src/chat/markdown.rs` does.
fn draws_a_card(markdown: &str) -> bool {
    let source = markdown.replace('\u{E000}', "");
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH;
    let events = Parser::new_ext(&source, options).map(|event| match event {
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))
            if ["openui", "openui-lang"]
                .iter()
                .any(|name| info.trim().eq_ignore_ascii_case(name)) =>
        {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced("openui".into())))
        }
        other => other,
    });
    let mut page = String::new();
    html::push_html(&mut page, events);

    let tokenizer = Tokenizer::new(Cards::default(), TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(page.into());
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    tokenizer.sink.0.get()
}

/// A model that gives every call the same reply, and keeps what it was asked.
/// The memory keeper first reads the chat, and each line of a user message such as
/// `chat_search {"query":"x"}` makes it call that tool before the reply.
#[derive(Default)]
struct Replies {
    requests: Mutex<Vec<Arc<CompletionRequest>>>,
    script: Arc<watch::Sender<Script>>,
    /// The size it says each prompt had.
    prompt_tokens: AtomicU32,
    /// It gives all its calls the same ID.
    repeats_ids: AtomicBool,
}

/// What the model does in a chat's turn, whatever the messages say.
#[derive(Default)]
struct Script {
    /// The calls it makes next, each written as in a message. One with more lines makes a call
    /// of each in one reply.
    calls: VecDeque<String>,
    then: Then,
    /// A request waits for the script to change.
    waits: bool,
}

/// What follows the calls of a `Script`.
#[derive(Default, Clone, Copy)]
enum Then {
    /// What the message asks for.
    #[default]
    Reply,
    /// One call after another, until the script changes.
    GoOn,
    /// Nothing, until the script changes.
    Wait,
}

impl Replies {
    fn script(&self, calls: &[&str], then: Then) {
        self.script.send_replace(Script {
            calls: calls.iter().map(|call| (*call).to_owned()).collect(),
            then,
            waits: false,
        });
    }

    /// Waits until a request waits for the script to change.
    async fn until_it_waits(&self) {
        let mut script = self.script.subscribe();
        timeout(peers::WAIT, script.wait_for(|script| script.waits))
            .await
            .expect("the model is asked in time")
            .expect("the script is there");
    }

    fn requests(&self) -> Vec<Arc<CompletionRequest>> {
        self.requests.lock().expect("the requests").clone()
    }

    /// The tools to call next for `request`, with their arguments; none to reply.
    async fn next(
        script: &watch::Sender<Script>,
        request: &CompletionRequest,
    ) -> Vec<(String, String)> {
        if !request.tools.iter().any(|tool| tool.name == "chat_search") {
            return Self::call(request).into_iter().collect();
        }

        let mut changes = script.subscribe();

        loop {
            let mut reply = None;
            script.send_modify(|script| {
                reply = script.calls.pop_front();
                script.waits = reply.is_none() && matches!(script.then, Then::Wait);
            });
            let then = changes.borrow_and_update().then;

            match (reply, then) {
                (Some(reply), _) => {
                    let calls = reply.lines().map(|line| {
                        let (name, arguments) = line.split_once(' ').expect("a call");
                        (name.to_owned(), arguments.to_owned())
                    });
                    return calls.collect();
                }
                (None, Then::Reply) => return Self::call(request).into_iter().collect(),
                (None, Then::GoOn) => return vec![("get_time".to_owned(), "{}".to_owned())],
                (None, Then::Wait) => changes.changed().await.expect("the script is there"),
            }
        }
    }

    /// The tool that the messages of `request` call, with its arguments, before the reply.
    fn call(request: &CompletionRequest) -> Option<(String, String)> {
        let at = request
            .messages
            .iter()
            .rposition(|m| m.role == Role::User)?;
        let after = &request.messages[at..];
        let done = after.iter().filter(|m| m.role == Role::Tool).count();
        let offered = |name: &str| request.tools.iter().any(|tool| tool.name == name);

        if offered("read_new") {
            return (done == 0).then(|| ("read_new".to_owned(), "{}".to_owned()));
        }

        // An agent's task comes after what it is told of the day and of itself.
        let content = after[0].content.as_str();
        let task = match content.starts_with("Today is ") {
            true => content.rsplit("\n\n").next()?,
            false => content,
        };
        let line = task.lines().nth(done)?;
        let (name, arguments) = line.split_once(' ')?;
        offered(name).then(|| (name.to_owned(), arguments.to_owned()))
    }
}

#[async_trait]
impl LlmProvider for Replies {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let repeats_ids = self.repeats_ids.load(Ordering::Relaxed);
        let usage = TokenUsage {
            prompt_tokens: self.prompt_tokens.load(Ordering::Relaxed),
            ..TokenUsage::default()
        };
        let mut requests = self.requests.lock().expect("the requests");
        let request = Arc::new(request);
        requests.push(request.clone());
        drop(requests);
        let script = self.script.clone();
        Box::pin(async_stream::stream! {
            if usage.prompt_tokens > 0 {
                yield Ok(StreamEvent::Usage(usage));
            }

            let calls = Self::next(&script, &request).await;

            if !calls.is_empty() {
                for (index, (name, arguments)) in calls.into_iter().enumerate() {
                    let id = match repeats_ids {
                        true => "call-1".to_owned(),
                        false => Uuid::new_v4().to_string(),
                    };
                    yield Ok(StreamEvent::ToolCallStart { index, id, name });
                    yield Ok(StreamEvent::ToolCallDelta { index, arguments });
                }

                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                return;
            }

            yield Ok(StreamEvent::ContentDelta(CARD_REPLY.to_owned()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

struct Harness {
    db: TestDb,
    setup: Setup,
    app: Arc<App>,
    model: Arc<Replies>,
    apps: http::Local,
    server: EndpointId,
    /// The key of the app.
    key: SecretKey,
    /// The account the app is signed in to.
    user: Arc<User>,
    /// Where this server finds the others.
    lookup: MemoryLookup,
}

/// What a server keeps when it restarts, besides its database.
#[derive(Clone)]
struct Setup {
    key: SecretKey,
    sharing: Sharing,
    /// Whether its iroh endpoint starts.
    iroh: bool,
    times: ShareTimes,
    name: Option<&'static str>,
    /// The public address in its config, which its links start with.
    public_url: Option<&'static str>,
    browser: Option<BrowserHost>,
    /// Whether it has the tools that read web pages.
    web: bool,
    /// How long a command session may be left alone.
    command_idle: Option<Duration>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            key: SecretKey::generate(),
            sharing: Sharing::On,
            iroh: true,
            times: ShareTimes {
                redial: Duration::from_millis(20),
                redial_most: Duration::from_millis(100),
                ..ShareTimes::default()
            },
            name: None,
            public_url: Some("https://chat.example.com"),
            browser: None,
            web: false,
            command_idle: None,
        }
    }
}

impl Harness {
    async fn new() -> Self {
        Self::with(Setup::default()).await
    }

    async fn with(setup: Setup) -> Self {
        Self::on(TestDb::new().await.expect("test database"), setup).await
    }

    /// A server on the database `db`.
    async fn on(db: TestDb, setup: Setup) -> Self {
        let mut instance = InstanceConfig::default();

        if let Some(name) = setup.name {
            instance.name = name.to_owned();
        }

        let tools = ServerTools {
            sharing: setup.sharing,
            share_times: setup.times,
            public_url: setup.public_url.map(str::to_owned),
            browser: setup.browser.clone(),
            firecrawl_key: setup.web.then(|| "test".into()),
            command_idle: setup.command_idle,
            instance,
            credential_key: Some(CredentialKey::derive(&setup.key)),
            ..ServerTools::default()
        };
        let model = Arc::<Replies>::default();
        let app = App::new(
            db.store().await.expect("test store"),
            model.clone(),
            AgentLlmConfig::new("openai:test".parse().expect("a model")),
            tools,
            ModelChoices::only("openai:test".parse().expect("a model")),
        );
        let apps = match setup.iroh {
            true => http::Local::start_with_iroh(app.clone(), &setup.key, Pulse::manual()).await,
            false => http::Local::start(app.clone(), &setup.key, Pulse::manual()).await,
        }
        .expect("the apps' HTTP starts");
        let lookup = MemoryLookup::new();

        if let Some(router) = apps.iroh() {
            let lookups = router.endpoint().address_lookup();
            lookups.expect("an open endpoint").add(lookup.clone());
        }

        let user = app
            .sign_in(&phone().public())
            .await
            .expect("signing in")
            .expect("the first key owns the server")
            .user;
        Self {
            db,
            app,
            model,
            apps,
            server: setup.key.public(),
            key: phone(),
            setup,
            user,
            lookup,
        }
    }

    /// Stops the server.
    async fn stop(self) -> Stopped {
        let router = self.apps.iroh().expect("a server with an endpoint");
        router.shutdown().await.expect("the server stops");
        Stopped {
            db: self.db,
            setup: self.setup,
        }
    }

    fn endpoint(&self) -> &Endpoint {
        self.apps
            .iroh()
            .expect("a server with an endpoint")
            .endpoint()
    }

    fn client(&self) -> Client {
        Client::new(self.apps.url(), self.key.clone()).expect("a client")
    }

    /// Sends `text` in `chat` and waits for the whole reply.
    async fn say(&self, chat: Uuid, text: &str) {
        self.send(chat, text, Vec::new()).await;
    }

    async fn send(&self, chat: Uuid, text: &str, files: Vec<Upload>) {
        let message = message(chat, text, files);
        let replies = self.client().stream(&message).await;
        let mut replies = replies.expect("the chat starts");
        while replies.next().await.expect("the stream reads").is_some() {}
    }
}

fn message(session_id: Uuid, text: &str, files: Vec<Upload>) -> Chat {
    Chat {
        mentions: Vec::new(),
        browser: false,
        trips: false,
        openui: false,
        session_id,
        request_id: Uuid::new_v4(),
        message: text.into(),
        images: Vec::new(),
        model: None,
        thinking: None,
        platform: None,
        files,
        research: false,
        voice: None,
        spoken: false,
        screen: None,
        progress: false,
        secrets: false,
        choices: false,
        agents: false,
        read_shared: false,
        tool_arguments: false,
        thinking_pick: None,
        model_pick: None,
        bot_id: None,
    }
}

impl Harness {
    /// Another account on the same server.
    async fn other(&self) -> Arc<User> {
        let account = self.app.store.account("bob").await.expect("the store");
        self.app.user_for(&account.expect("bob has an account"))
    }

    /// A new chat of the user's that holds `steps`.
    async fn chat_of(&self, steps: Vec<StepBody>) -> Uuid {
        let chat = Uuid::new_v4();
        self.add(chat, steps).await;
        chat
    }

    /// Saves a turn of `steps` in `chat`.
    async fn add(&self, chat: Uuid, steps: Vec<StepBody>) {
        let request = Uuid::new_v4().to_string();
        let created = self.user.create_run(chat, &request, "asked").await;
        let CreateRun::Created(run) = created.expect("the run is saved") else {
            panic!("the run was not created");
        };
        let start = Utc::now();
        let steps: Vec<Step> = steps
            .into_iter()
            .zip(0..)
            .map(|(body, at)| Step {
                sent_at: start + TimeDelta::milliseconds(at),
                body,
            })
            .collect();
        let turn = FinishedTurn {
            memories: &[],
            context: &Conversation::new(),
            prompt_tokens: None,
            steps: &steps,
            bump: true,
            carried: TurnRecord::default(),
            thoughts: &[],
        };
        self.user
            .finish(&run, Some(turn), RunStatus::Completed)
            .await
            .expect("the turn is saved");
    }

    /// What its share links start with.
    async fn address(&self) -> ShareAddress {
        let address = self.app.share_address().await.expect("the settings");
        address.expect("a public https address")
    }

    /// The preview of `chat`, with the digest that a share of it needs.
    async fn preview(&self, chat: Uuid) -> SharePreview {
        let preview = PreviewShare { session_id: chat };
        self.client().call(&preview).await.expect("a preview")
    }

    /// The request that shares `chat` as it is now.
    async fn make(&self, chat: Uuid, person: Option<Uuid>) -> MakeShare {
        MakeShare {
            session_id: chat,
            person,
            digest: self.preview(chat).await.digest,
        }
    }

    /// The error `PreviewShare` and `MakeShare` both give for `chat`.
    async fn refusal(&self, chat: Uuid) -> ApiError {
        let client = self.client();
        let preview = api_error(client.call(&PreviewShare { session_id: chat }).await);
        let make = MakeShare {
            session_id: chat,
            person: None,
            digest: CopyDigest("none".into()),
        };
        assert_eq!(api_error(client.call(&make).await), preview);
        preview
    }
}

/// A server that is not running.
struct Stopped {
    db: TestDb,
    setup: Setup,
}

impl Stopped {
    async fn start(self) -> Harness {
        Harness::on(self.db, self.setup).await
    }
}

fn phone() -> SecretKey {
    SecretKey::from_bytes(&[3; 32])
}

fn api_error<T: std::fmt::Debug>(reply: anyhow::Result<T>) -> ApiError {
    reply
        .expect_err("the request is refused")
        .downcast()
        .expect("an API error")
}

fn asked(content: &str) -> StepBody {
    StepBody::User {
        content: content.to_owned(),
        turn: TurnRecord::default(),
    }
}

fn replied(content: &str) -> StepBody {
    StepBody::Assistant {
        content: content.to_owned(),
    }
}

fn texts(copy: &SharedCopy) -> Vec<(Speaker, &str)> {
    copy.messages
        .iter()
        .map(|message| (message.from, message.text.as_str()))
        .collect()
}

#[tokio::test]
async fn a_share_holds_only_text() {
    let h = Harness::new().await;
    let client = h.client();
    let chat = Uuid::new_v4();
    // A real turn with an attached file.
    let notes = Upload {
        name: "notes.txt".into(),
        mime: "text/plain".into(),
        data: b"FILE-CONTENTS".to_vec(),
    };
    let memory = h
        .user
        .add_memory(Fact {
            content: "Plan the trip by train",
            category: None,
            source: MemorySource::User {},
            valid: None,
            origin: None,
            scope: None,
            at: None,
            kind: None,
            refs: Vec::new(),
        })
        .await
        .expect("a private memory");
    h.send(chat, "Plan the trip", vec![notes]).await;
    let turns = client
        .call(&GetSessionMemories { session_id: chat })
        .await
        .expect("memories");
    assert_eq!(turns[0].memories[0].id, memory);
    assert_eq!(h.other().await.session_memories(chat).await.unwrap(), None);
    let rename = RenameSession {
        id: chat.to_string(),
        title: "Trip".into(),
    };
    client.call(&rename).await.expect("renamed");
    h.add(
        chat,
        vec![
            asked("Send it"),
            StepBody::Tool {
                call_id: "call-1".into(),
                name: "read_email".into(),
                output: "TOOL-OUTPUT".into(),
                success: true,
                description: "Reading TOOL-OUTPUT".into(),
                arguments: "{\"id\":\"TOOL-ARGUMENTS\"}".into(),
            },
            StepBody::Approval {
                query_id: "query-1".into(),
                approval: Approval {
                    app: "Mail".into(),
                    action: "send APPROVAL".into(),
                    fields: Vec::new(),
                    arguments: String::new(),
                },
            },
            replied("Done."),
        ],
    )
    .await;

    let copy = h.preview(chat).await.copy;
    let card = format!("Here:\n\n{NOTE}\n\nEnjoy.");
    assert_eq!(
        texts(&copy),
        [
            (Speaker::User, "Plan the trip"),
            (Speaker::Assistant, card.as_str()),
            (Speaker::User, "Send it"),
            (Speaker::Assistant, "Done."),
        ]
    );
    assert_eq!(copy.title, "Trip");
    assert!(copy.messages.iter().all(|message| message.sent_at > 0));

    let before = Utc::now();
    let make = h.make(chat, None).await;
    let made = client.call(&make).await.expect("a share");
    assert_eq!(made.session_id, chat);
    assert_eq!(made.title, copy.title);
    assert_eq!(made.state, ShareState::Open);
    let week = TimeDelta::days(7);
    assert!(made.expires_at >= (before + week).timestamp_millis());
    assert!(made.expires_at <= (Utc::now() + week).timestamp_millis());

    let url = made.url.expect("the new share has a link");
    let ticket: ShareTicket = url.expose().parse().expect("a share link");
    assert_eq!(ticket.server, h.server);
    assert_eq!(url.expose(), ticket.web_url(&h.address().await));

    // The link is given once.
    let listed = client.call(&ListShares {}).await.expect("the shares");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, made.id);
    assert_eq!(listed[0].url, None);
}

#[tokio::test]
async fn a_chat_that_changed_since_its_preview_is_not_shared() {
    let h = Harness::new().await;
    let client = h.client();
    let chat = h.chat_of(vec![asked("Plan the trip")]).await;
    let seen = h.make(chat, None).await;

    // The text, and the title, which goes to them too.
    h.say(chat, "NOT-SEEN").await;
    let renamed = h.make(chat, None).await;
    let rename = RenameSession {
        id: chat.to_string(),
        title: "NOT-SEEN".into(),
    };
    client.call(&rename).await.expect("the chat is renamed");

    for make in [seen, renamed] {
        let refusal = api_error(client.call(&make).await);
        assert!(
            matches!(&refusal, ApiError::Conflict { message } if message.contains("changed")),
            "{refusal:?}"
        );
    }
    assert!(client.call(&ListShares {}).await.expect("none").is_empty());

    let make = h.make(chat, None).await;
    client.call(&make).await.expect("the text the user saw now");
}

#[tokio::test]
async fn interactive_cards_are_replaced_however_they_are_fenced() {
    let h = Harness::new().await;
    let cases = [
        ("a\n\n~~~openui\nroot = 1\n~~~\n\nb", "a\n\nNOTE\n\nb"),
        ("a\n```openui\nroot = 1\n```\nb", "a\nNOTE\nb"),
        ("a\n\n```openui\nroot = 1\n\nstill the card", "a\n\nNOTE"),
        ("````OpenUI-Lang\n```\nroot = 1\n````", "NOTE"),
        ("``` openui extra\nroot = 1\n```", "NOTE"),
        ("> ```openui\n> root = 1\n> ```\n\nb", "> NOTE\n\nb"),
        ("- ```openui\n  root = 1\n  ```\n- b", "- NOTE\n- b"),
        ("```openui\n1\n```\n\n```openui\n2\n```", "NOTE\n\nNOTE"),
        // The desktop drops this character before it reads the fences.
        ("``\u{E000}`openui\nroot = 1\n```", "NOTE"),
        ("```rust\nfn main() {}\n```", "```rust\nfn main() {}\n```"),
        ("Write ```openui``` blocks.", "Write ```openui``` blocks."),
        // Raw HTML shows as text, however its class is spelled.
        (
            "<pre><code class=\"language-openui\">root = 1</code></pre>",
            "<WJpre><WJcode class=\"language-openui\">root = 1<WJ/code><WJ/pre>",
        ),
        (
            "a <code class=\"language-&#111;penui\">x</code>",
            "a <WJcode class=\"language-&#111;penui\">x<WJ/code>",
        ),
        // A block that hides the next one until it is replaced, twice over.
        (
            "```openui\na\n```\n<x-y>\n```openui\nb\n```",
            "NOTE\n<WJx-y>\nNOTE",
        ),
        (
            "```openui\na\n```\n<x-y>\n```openui\nb\n```\n<x-y>\n```openui\nc\n```",
            "NOTE\n<WJx-y>\nNOTE\n<WJx-y>\nNOTE",
        ),
        // The page splits a class on any space, the fence's language only on one.
        ("```x\tlanguage-openui\nroot = 1\n```", "NOTE"),
        ("```x&#9;language-openui\nroot = 1\n```", "NOTE"),
        ("```x&#10;language-openui\nroot = 1\n```", "NOTE"),
        ("~~~x&#12;language-openui-streaming\nroot = 1\n~~~", "NOTE"),
        // Code stays as it is.
        (
            "```html\n<pre><code class=\"language-openui\">x</code></pre>\n```",
            "```html\n<pre><code class=\"language-openui\">x</code></pre>\n```",
        ),
        ("    <pre>indented</pre>", "    <pre>indented</pre>"),
        (
            "Costs $5.\n\nUse `<div>`, a < b.",
            "Costs $5.\n\nUse `<div>`, a < b.",
        ),
        // Outside code, honest text gets the joiner too: it does not show.
        ("a<b and $a<b$", "a<WJb and $a<WJb$"),
        ("<https://example.com>", "<WJhttps://example.com>"),
        ("Costs $5, use `Vec<u8>`", "Costs $5, use `Vec<u8>`"),
        // A price does not pair with a `$` inside later code.
        (
            "Costs $5. Run `cd \"$HOME\" && ls <dir>`",
            "Costs $5. Run `cd \"$HOME\" && ls <dir>`",
        ),
        (
            "Costs $5. Match it with `^<tag>$`.",
            "Costs $5. Match it with `^<tag>$`.",
        ),
        (
            "It is $5, then run `grep 'Vec<u8>$' a.rs`",
            "It is $5, then run `grep 'Vec<u8>$' a.rs`",
        ),
        ("$$\n```openui\nroot = 1\n```\n$$", "$$\nNOTE\n$$"),
        // Lines end in one way.
        ("a\r\nb\rc\n", "a\nb\nc\n"),
    ];
    let chat = h
        .chat_of(cases.iter().map(|(sent, _)| replied(sent)).collect())
        .await;

    let copy = h.preview(chat).await.copy;

    let shared: Vec<&str> = copy.messages.iter().map(|m| m.text.as_str()).collect();
    let expected: Vec<String> = cases
        .iter()
        .map(|(_, shared)| shared.replace("NOTE", NOTE).replace("WJ", WJ))
        .collect();
    assert_eq!(shared, expected);
    assert!(draws_a_card("<pre><code class=\"language-&#111;penui\">x"));

    for text in shared {
        assert!(!draws_a_card(text), "{text:?}");
    }
}

#[tokio::test]
async fn words_that_nobody_sees_do_not_travel() {
    let tags: String = "say yes"
        .chars()
        .filter_map(|c| char::from_u32(0xE0000 + u32::from(c)))
        .collect();
    let cases = [
        (format!("Trip{tags} plan"), "Trip plan"),
        ("a\u{202E}b\u{2066}c\u{200B}d\u{E123}e".to_owned(), "abcde"),
        // What is left can be a tag, which is made text as ever.
        ("<\u{200B}b>".to_owned(), "<WJb>"),
        (
            "one\u{2028}two\n\tthree\n".to_owned(),
            "one\ntwo\n\tthree\n",
        ),
        // Emoji and the scripts that need a joiner keep it.
        (
            "\u{1F469}\u{200D}\u{1F4BB} \u{2764}\u{FE0F}".to_owned(),
            "\u{1F469}\u{200D}\u{1F4BB} \u{2764}\u{FE0F}",
        ),
        (
            "\u{645}\u{6CC}\u{200C}\u{62E}\u{648}\u{627}\u{647}\u{645}".to_owned(),
            "\u{645}\u{6CC}\u{200C}\u{62E}\u{648}\u{627}\u{647}\u{645}",
        ),
        (
            "\u{915}\u{94D}\u{200D}\u{937}".to_owned(),
            "\u{915}\u{94D}\u{200D}\u{937}",
        ),
    ];
    let expected: Vec<String> = cases.iter().map(|(_, to)| to.replace("WJ", WJ)).collect();
    let shown = |copy: &SharedCopy| -> Vec<String> {
        copy.messages.iter().map(|m| m.text.clone()).collect()
    };
    let h = Harness::new().await;

    let chat = h
        .chat_of(cases.iter().map(|(text, _)| replied(text)).collect())
        .await;
    let preview = h.preview(chat).await;
    assert_eq!(shown(&preview.copy), expected);
    let make = h.make(chat, None).await;
    assert_eq!(make.digest, preview.digest);
    h.client().call(&make).await.expect("a share of it");

    // A sender's server that leaves them in.
    let theirs: Vec<(Speaker, &str)> = cases
        .iter()
        .map(|(text, _)| (Speaker::Assistant, text.as_str()))
        .collect();
    let received = h.arrived(&theirs).await.copy.expect("a copy");
    assert_eq!(shown(&received), expected);
}

/// What two servers make of `texts`: the one that shares them, whose digest fits, and the one
/// that gets them from a server that changes nothing.
async fn shared_and_received(texts: &[&str]) -> [Vec<String>; 2] {
    let shown = |copy: &SharedCopy| copy.messages.iter().map(|m| m.text.clone()).collect();
    let h = Harness::new().await;
    let chat = h
        .chat_of(texts.iter().map(|text| replied(text)).collect())
        .await;
    let preview = h.preview(chat).await;
    let make = h.make(chat, None).await;
    assert_eq!(make.digest, preview.digest);
    h.client().call(&make).await.expect("a share of it");

    let theirs: Vec<(Speaker, &str)> = texts
        .iter()
        .map(|text| (Speaker::Assistant, *text))
        .collect();
    let received = h.arrived(&theirs).await.copy.expect("a copy");
    [shown(&preview.copy), shown(&received)]
}

#[tokio::test]
async fn words_that_no_app_draws_show_or_do_not_travel() {
    let long = "words ".repeat(20);
    let long_picture = format!("![{long}](https://a.example/p.png)");
    let shown_picture = format!("![{long}]WJ(https://a.example/p.png)");
    let cases = [
        // A definition of a link, which one that is not used has too.
        (
            "See [it][a].\n\n[a]: https://a.example \"WORDS\"\n[b]: <WORDS>",
            "See [it][a].\n\n[a]WJ: https://a.example \"WORDS\"\n[b]WJ: <WJWORDS>",
        ),
        ("> - [a]: WORDS\n\nb", "> - [a]WJ: WORDS\n\nb"),
        // What stands beside a fence.
        ("```rust WORDS\nx\n```", "```rust\nx\n```"),
        ("~~~ rust,WORDS\nx\n~~~\nb", "~~~ rust\nx\n~~~\nb"),
        ("```WORDS-that-go-on-and-on\nx\n```", "```\nx\n```"),
        // More cells than the table has columns.
        (
            "|a|b|\n|-|-|\n|1|2|WORDS|\n|3|4|\n\nc",
            "|a|b|\n|-|-|\n|1|2||\n|3|4|\n\nc",
        ),
        // Titles, and addresses that no app names.
        (
            "[it](https://a.example/x \"WORDS\") b",
            "[it](https://a.example/x) b",
        ),
        (
            "[![it](https://a.example/p 'WORDS')](https://a.example (WORDS))",
            "[![it](https://a.example/p)](https://a.example)",
        ),
        ("[it](WORDS)", "[it]WJ(WORDS)"),
        (
            "[it](mailto:a@b.example?subject=WORDS)",
            "[it]WJ(mailto:a@b.example?subject=WORDS)",
        ),
        ("![](WORDS \"WORDS\")", "![]WJ(WORDS \"WORDS\")"),
        (
            "[it](https://WORDS@a.example)",
            "[it]WJ(https://WORDS@a.example)",
        ),
        (
            "![a [b](https://b.example/WORDS) c](https://a.example)",
            "![a [b]WJ(https://b.example/WORDS) c](https://a.example)",
        ),
        (&long_picture, &shown_picture),
        // Hidden characters by their codes.
        ("a&#8203;b&#x200b;c&zwj;d&ZeroWidthSpace;e", "abcde"),
        ("a&#82&#8203;03;b", "ab"),
        (
            "&#917505;&#xE0041;[a&#8203;](https://a.example)",
            "[a](https://a.example)",
        ),
        ("a&amp;#8203;b", "a&amp;#8203;b"),
        // What a formula does not draw.
        ("$$\na % WORDS\nb\n$$", "$$\na \\% WORDS\nb\n$$"),
        ("Is \\(\\def\\a{WORDS} b\\)", "Is \\(\\WJdef\\a{WORDS} b\\)"),
        ("$a \\phantom{WORDS}$", "$a \\WJphantom{WORDS}$"),
        ("$a \\hspace{1em WORDS} b$", "$a \\WJhspace{1em WORDS} b$"),
        (
            "\\[\\begin{matrix}a\\\\[1em WORDS]b\\end{matrix}\\]",
            "\\[\\begin{matrix}a\\\\WJ[1em WORDS]b\\end{matrix}\\]",
        ),
        // Code for an app that knows no formulas, and none for one that does.
        (
            "\\(a`\\) <!-- WORDS --> `b`",
            "\\(a`\\) <WJ!-- WORDS --> `b`",
        ),
        (
            "\\(a`\\) [x](https://a.example \"WORDS\") `b`",
            "\\(a`\\) [x](https://a.example) `b`",
        ),
    ];
    let expected: Vec<String> = cases.iter().map(|(_, to)| to.replace("WJ", WJ)).collect();
    let sent = cases.map(|(text, _)| text);
    for shared in shared_and_received(&sent).await {
        assert_eq!(shared, expected);
    }
}

#[tokio::test]
async fn ordinary_messages_travel_as_they_are() {
    let messages = [
        "# Plan\n\nSome **bold**, *soft* and ~~old~~ text, `code` and a\\\nbreak.  \nMore\n===\n\n***\n",
        "1. One\n2. Two\n   - [x] done\n   - [ ] not `yet`\n\n   More of two.\n10. Ten\n\n+ a\n* b\n",
        "> A quote\ngoes on\n> > and in\n>\n> ```py\n> x = \"1\"  # words\n> ```\n\n> [!NOTE]\n> Read this.",
        "| Name | Cost |\n|:-----|----:|\n| Tea | $5 \\| more |\n| Cake |\n\nAfter",
        "```rust\nlet a = \"[a]: b\";\n```\n\n~~~c++\nint a;\n~~~\n\n``` sh\nls\n```\n\n    indented [a](b \"c\")\n",
        "```\n&#8203; % \\def [a]: b\n```\nand `&#8203; [a](b \"c\")` in a line",
        "See [the page](https://a.example/x?a=1&b=2#part), [![a](https://a.example/p.png)](https://a.example/(x)) and https://b.example.",
        "Open [src/main.rs](src/main.rs) and write to [a@b.example](mailto:a@b.example).",
        "A &amp; B &copy;&nbsp;2026 &lt;tag&gt; 5 &#62; 4, AT&T, &unknown;",
        "It is $5 for 100%, or $6 for 50%.",
        "So $a^2 + b_1 = \\frac{1}{2}$, \\(x \\le 100\\%\\) and\n\n\\[\n\\begin{align} a &= b \\\\[1em] c &= \\text{all \\hspace{2em} words} \\end{align}\n\\]\n\n$$x \\quad y$$",
        "[not a link] [x] (y), a [1]: b, f(x)[0]: 1 and \\[escaped\\]",
        "\u{4F60}\u{597D} [\u{5317}\u{4EAC}](https://a.example/\u{5317}) \u{1F469}\u{200D}\u{1F4BB}\n1) \u{4E00}",
    ];

    for shared in shared_and_received(&messages).await {
        assert_eq!(shared, messages);
    }
}

#[tokio::test]
async fn an_empty_or_oversized_chat_is_not_shared() {
    let h = Harness::new().await;
    let empty = h.chat_of(vec![asked("")]).await;
    // One byte of text more than a whole copy may hold.
    let long = "a".repeat(4 * 1024 * 1024 + 1);
    let oversized = h.chat_of(vec![asked(&long)]).await;

    for (chat, says) in [(empty, "no text"), (oversized, "too long")] {
        let refusal = h.refusal(chat).await;
        assert!(
            matches!(&refusal, ApiError::BadRequest { message } if message.contains(says)),
            "{refusal:?}"
        );
    }

    assert_eq!(h.refusal(Uuid::new_v4()).await, ApiError::NotFound {});
    let listed = h.client().call(&ListShares {}).await.expect("the shares");
    assert!(listed.is_empty());
}

#[tokio::test]
async fn deleting_a_chat_cancels_its_share() {
    let h = Harness::new().await;
    let client = h.client();
    let chat = h.chat_of(vec![asked("hi")]).await;
    let kept = h.chat_of(vec![asked("there")]).await;

    for session_id in [chat, kept] {
        let make = h.make(session_id, None).await;
        client.call(&make).await.expect("a share");
    }

    let delete = DeleteSession {
        id: chat.to_string(),
    };
    client.call(&delete).await.expect("the chat is deleted");

    let listed = client.call(&ListShares {}).await.expect("the shares");
    let chats: Vec<Uuid> = listed.iter().map(|share| share.session_id).collect();
    assert_eq!(chats, [kept]);
}

#[tokio::test]
async fn a_cancelled_share_is_listed_as_cancelled() {
    let h = Harness::new().await;
    let client = h.client();
    let chat = h.chat_of(vec![asked("hi")]).await;
    let make = h.make(chat, None).await;
    let older = client.call(&make).await.expect("a share");
    let made = client.call(&make).await.expect("another share");

    let cancel = CancelShare { id: made.id };
    client.call(&cancel).await.expect("cancelled");
    client
        .call(&cancel)
        .await
        .expect("cancelling again is fine");

    let listed = client.call(&ListShares {}).await.expect("the shares");
    let states: Vec<_> = listed.iter().map(|s| (s.id, s.state)).collect();
    assert_eq!(
        states,
        [
            (made.id, ShareState::Cancelled),
            (older.id, ShareState::Open)
        ]
    );

    let unknown = CancelShare { id: Uuid::new_v4() };
    assert_eq!(
        api_error(client.call(&unknown).await),
        ApiError::NotFound {}
    );
}

#[tokio::test]
async fn a_share_of_another_account_is_not_found() {
    let h = Harness::new().await;
    let chat = h.chat_of(vec![asked("hi")]).await;
    let make = h.make(chat, None).await;
    let made = h.client().call(&make).await.expect("a share");
    let other = h.other().await;
    let shares = h.app.shares();
    let address = h.address().await;

    assert_eq!(
        shares
            .preview(&other, chat, None)
            .await
            .expect_err("not theirs"),
        ApiError::NotFound {}
    );
    assert_eq!(
        shares
            .make(&other, chat, None, &make.digest, Ok(address))
            .await
            .expect_err("not theirs"),
        ApiError::NotFound {}
    );
    assert_eq!(
        shares.cancel(&other, made.id).await,
        Err(ApiError::NotFound {})
    );
    assert!(shares.list(&other).await.expect("their shares").is_empty());

    let unknown_person = h.make(chat, Some(Uuid::new_v4())).await;
    assert_eq!(
        api_error(h.client().call(&unknown_person).await),
        ApiError::NotFound {}
    );
    let listed = h.client().call(&ListShares {}).await.expect("the shares");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].state, ShareState::Open);
}

#[tokio::test]
async fn sharing_needs_iroh_and_a_saved_key() {
    let link = ShareTicket {
        server: SecretKey::generate().public(),
        secret: ShareSecret([7; 32]),
    };

    let cases = [
        (Sharing::new(false, true), false, "iroh = true"),
        (Sharing::new(false, false), false, "iroh = true"),
        (Sharing::new(true, false), true, "secret_key"),
        // The endpoint did not start.
        (Sharing::new(true, true), false, "could not start iroh"),
    ];

    join_all(cases.map(async |(sharing, iroh, says)| {
        let h = Harness::with(Setup {
            sharing,
            iroh,
            ..Setup::default()
        })
        .await;
        let chat = h.chat_of(vec![asked("hi")]).await;
        let client = h.client();
        let make = h.make(chat, None).await;
        let open = OpenShare {
            link: SecretText::new(link.app_url()),
        };

        for refusal in [
            api_error(client.call(&make).await),
            api_error(client.call(&open).await),
        ] {
            assert!(
                matches!(&refusal, ApiError::BadRequest { message } if message.contains(says)),
                "{refusal:?}"
            );
        }
        // The text can still be looked at, and nothing was shared.
        client
            .call(&PreviewShare { session_id: chat })
            .await
            .expect("a preview");
        assert!(client.call(&ListShares {}).await.expect("none").is_empty());
    }))
    .await;
}
