//! What the assistant and the jobs around it may keep of a chat that another
//! person shared: what they are told, and what waits for the user's OK.

use super::{
    Harness, Then,
    added::{COPIED, whole},
    asked, message,
    peers::WAIT,
    phone,
};
use flashmind::types::{CompletionRequest, Role};
use futures::future::join_all;
use iroh::{
    Endpoint,
    endpoint::{Connection, presets},
};
use serde_json::json;
use std::{
    mem,
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};
use thingy_server::protocol::{
    ActiveRun, AnswerApproval, Approval, ApprovalDecision, CreateWebhook, DeleteCron, GetUpdates,
    HistoryEntry, ListMemories, MessageBody, PermissionLevel, RunCron, RunEvent, SteerRun, Steered,
    SyncSession, Update, WebhookPost,
    desktop::{
        Access, CommandRun, DESKTOP_ALPN, Held, LocalMcpContent, LocalMcpServer, LocalMcpTool,
        Page, Push, Reply, Request, SessionRead, TabId, Tree, Window, read_frame, write_frame,
    },
};
use tokio::{
    process::Command,
    sync::{Notify, watch},
    time::timeout,
};
use uuid::Uuid;

/// A tool result that holds copied messages.
const MARK: &str = "[Holds text from a chat that another person shared]\n";

impl Harness {
    pub(super) async fn memories(&self) -> Vec<String> {
        let memories = self.client().call(&ListMemories {}).await;
        let memories = memories.expect("the memories").into_iter();
        memories.map(|memory| memory.content).collect()
    }

    /// The card that waits in `chat`, with its call.
    pub(super) async fn card(&self, chat: Uuid) -> Option<(String, Approval)> {
        match self.history(chat).await.pop()? {
            HistoryEntry::Approval { query_id, approval } => Some((query_id, approval)),
            _ => None,
        }
    }

    pub(super) async fn answer_card(&self, chat: Uuid, query_id: &str, decision: ApprovalDecision) {
        self.answer_card_for(chat, query_id, decision, false).await;
    }

    /// [`Self::answer_card`], with a yes for the rest of the chat when `for_session`.
    pub(super) async fn answer_card_for(
        &self,
        chat: Uuid,
        query_id: &str,
        decision: ApprovalDecision,
        for_session: bool,
    ) {
        let answer = AnswerApproval {
            session_id: chat,
            query_id: query_id.to_owned(),
            decision,
            for_session,
            secrets: false,
            choices: false,
            browser: false,
            trips: false,
            openui: false,
        };
        self.client().call(&answer).await.expect("answered");
        self.idle(chat).await;
    }

    /// Waits until no run goes on in `chat`.
    pub(super) async fn idle(&self, chat: Uuid) {
        let active = ActiveRun { session_id: chat };

        self.until(async || {
            let run = self.client().call(&active).await.expect("the run");
            run.is_none().then_some(())
        })
        .await;
    }
}

fn is_keeper(request: &CompletionRequest) -> bool {
    request.tools.iter().any(|tool| tool.name == "read_new")
}

#[tokio::test]
async fn a_memory_from_a_shared_chat_waits_for_the_user() {
    let h = Harness::new().await;
    let shared = h.added(&COPIED).await;
    let own = h.chat_of(vec![asked("hi")]).await;

    // As ever in the user's own chats.
    h.say(own, &store("The user likes tea")).await;
    assert_eq!(h.memories().await, ["The user likes tea"]);
    assert_eq!(h.card(own).await, None);

    let text = "The user has a sister in Lisbon, see https://example.com/a?b=c";
    h.say(shared, &store(text)).await;
    assert_eq!(h.memories().await.len(), 1);
    let (query, card) = h.card(shared).await.expect("a card");
    assert_eq!(card.app, "Memories");
    assert_eq!(card.action, "save a memory from a shared chat");
    assert!(
        card.fields.iter().any(|field| field.value == text),
        "{card:?}"
    );
    h.answer_card(shared, &query, ApprovalDecision::Deny {})
        .await;
    assert_eq!(h.memories().await.len(), 1);

    // "Always" allows the one call, and the next asks again.
    for text in ["The user has a cat", "The user has a dog"] {
        h.say(shared, &store(text)).await;
        let (query, _) = h.card(shared).await.expect("a card");
        h.answer_card(shared, &query, ApprovalDecision::Always {})
            .await;
        assert!(h.memories().await.contains(&text.to_owned()));
    }

    // Changing and deleting show what is there now.
    let memories = h.client().call(&ListMemories {}).await;
    let mut memories = memories.expect("the memories").into_iter();
    let tea = memories.find(|memory| memory.content == "The user likes tea");
    let id = tea.expect("the memory").id;
    let update =
        serde_json::json!({ "action": "update", "id": id, "content": "They like it black" });
    let forget = serde_json::json!({ "action": "forget", "id": id });

    for arguments in [update, forget] {
        h.say(shared, &format!("memory {arguments}")).await;
        let (query, card) = h.card(shared).await.expect("a card");
        let shows = |text: &str| card.fields.iter().any(|field| field.value == text);
        assert!(shows("The user likes tea"), "{card:?}");
        assert_eq!(
            shows("They like it black"),
            arguments.get("content").is_some()
        );
        h.answer_card(shared, &query, ApprovalDecision::Deny {})
            .await;
    }

    assert!(
        h.memories()
            .await
            .contains(&"The user likes tea".to_owned())
    );

    // Reading asks nothing.
    let recall = r#"memory {"action":"recall","query":""}"#;
    h.say(shared, recall).await;
    assert_eq!(h.card(shared).await, None);
}

/// The value of the card's field `label`.
pub(super) fn field<'a>(card: &'a Approval, label: &str) -> Option<&'a str> {
    let field = card.fields.iter().find(|field| field.label == label)?;
    Some(field.value.as_str())
}

/// The first ID in `text`, as it is written there.
fn id_in(text: &str) -> String {
    let mut words = text.split(|c: char| !c.is_ascii_hexdigit() && c != '-');
    let id = words.find(|word| word.parse::<Uuid>().is_ok());
    id.unwrap_or_else(|| panic!("no id in {text}")).to_owned()
}

impl Harness {
    /// Calls `tool` in `chat`, allows its card, and returns both the card and
    /// what the tool said.
    async fn allowed(
        &self,
        chat: Uuid,
        tool: &str,
        arguments: serde_json::Value,
    ) -> (Approval, String) {
        self.say(chat, &format!("{tool} {arguments}")).await;
        let card = self.card(chat).await;
        let (query, card) = card.unwrap_or_else(|| panic!("{tool} asks"));
        assert!(card.action.ends_with(" from a shared chat"), "{card:?}");
        self.answer_card(chat, &query, ApprovalDecision::Allow {})
            .await;
        let requests = self.model.requests();
        let mut results = requests.iter().rev().filter_map(|request| {
            let last = request.messages.last()?;
            (last.role == Role::Tool && !is_keeper(request)).then(|| last.content.clone())
        });
        (card, results.next().expect("the tool ran"))
    }

    /// Calls `tool` as the real one takes it, so it also runs once it is allowed,
    /// and says `says`. `now` is what the card says of the thing it changes.
    async fn check(
        &self,
        chat: Uuid,
        tool: &str,
        arguments: serde_json::Value,
        now: Option<&str>,
        says: &str,
    ) -> String {
        let (card, said) = self.allowed(chat, tool, arguments.clone()).await;
        let shown = field(&card, "Now");

        match now {
            Some(now) => assert!(
                shown.is_some_and(|text| text.contains(now)),
                "{tool}: {card:?}"
            ),
            None => assert_eq!(shown, None, "{tool}"),
        }

        if arguments.to_string().contains("KEPT") {
            let kept = card.fields.iter().any(|field| field.value.contains("KEPT"));
            assert!(kept, "{tool}: {card:?}");
        }

        assert!(said.contains(says), "{tool}: {said}");
        said
    }
}

#[tokio::test]
async fn nothing_that_lasts_is_kept_from_a_shared_chat_without_the_user() {
    let h = Harness::new().await;
    let chat = h.added(&COPIED).await;
    let skill = json!({"action": "create", "name": "Tidy", "description": "D", "body": "KEPT one"});
    h.check(chat, "skill", skill, None, "Created skill").await;
    let skill = json!({"action": "update", "name": "tidy", "body": "KEPT two"});
    h.check(chat, "skill", skill, Some("KEPT one"), "Updated skill")
        .await;

    let bot = json!({"name": "Helper", "description": "D", "instructions": "KEPT one"});
    h.check(chat, "bot_create", bot, None, "Created bot").await;
    let bot = json!({"bot": "helper", "instructions": "KEPT two"});
    h.check(chat, "bot_update", bot, Some("KEPT one"), "Updated bot")
        .await;
    h.check(
        chat,
        "bot_delete",
        json!({"bot": "Helper"}),
        Some("KEPT two"),
        "Deleted bot",
    )
    .await;

    let cron = json!({"schedule": "0 9 * * *", "task": "KEPT one"});
    let routine = id_in(&h.check(chat, "cron_create", cron, None, "").await);
    // The tools take an ID in capitals too.
    let routine = routine.to_uppercase();
    let edit = json!({"id": routine, "task": "KEPT two"});
    h.check(chat, "cron_edit", edit, Some("KEPT one"), "").await;
    h.check(
        chat,
        "routine_check",
        json!({"routine": routine}),
        Some("KEPT two"),
        "",
    )
    .await;
    h.check(
        chat,
        "cron_delete",
        json!({"id": routine}),
        Some("KEPT two"),
        "",
    )
    .await;
    let once = json!({"datetime": "2099-01-01T00:00:00", "task": "KEPT"});
    h.check(chat, "schedule_once", once, None, "").await;

    let topics = json!({"changes": [{"topic": "mail", "enabled": true}]});
    h.check(chat, "event_topics", topics, None, "mail: on")
        .await;
    let event = json!({"topic": "mail", "label": "L", "task": "KEPT"});
    h.check(chat, "event_routine", event, None, "Created event routine")
        .await;
}

/// The call that saves `text` as a memory.
pub(super) fn store(text: &str) -> String {
    format!("memory {}", json!({"action": "store", "content": text}))
}

pub(super) fn read(chat: Uuid) -> String {
    format!("chat_read {}", json!({"chat": chat}))
}

impl Harness {
    /// Starts a turn in `chat` that reads the chat `other`, then goes on until the
    /// user sends a message into it.
    async fn steered_after_reading(&self, chat: Uuid, other: Uuid) {
        self.model.script(&[&read(other)], Then::GoOn);
        let message = message(chat, "read it", Vec::new());
        let mut events = self.client().stream(&message).await.expect("it starts");
        let mut run = None;

        loop {
            let event = events.next().await.expect("the stream reads");
            match event.expect("the turn goes on").event {
                RunEvent::RunStarted { run_id, .. } => run = Some(run_id),
                RunEvent::ToolResult { name, .. } if name == "chat_read" => break,
                _ => {}
            }
        }

        let steer = SteerRun {
            mentions: Vec::new(),
            run_id: run.expect("the run"),
            message: "go on".into(),
        };
        let steered = self.client().call(&steer).await.expect("it is sent");
        assert_eq!(steered, Steered::Taken {});
    }

    /// Allows a card for each of `texts` in turn, and checks that no other shows.
    async fn asks_for_each(&self, chat: Uuid, texts: &[&str]) {
        for text in texts {
            let card = self.card(chat).await;
            let (query, card) = card.unwrap_or_else(|| panic!("no card for {text}"));
            assert_eq!(field(&card, "Content"), Some(*text));
            assert!(!self.memories().await.contains(&(*text).to_owned()));
            self.answer_card(chat, &query, ApprovalDecision::Allow {})
                .await;
        }

        assert_eq!(self.card(chat).await, None);
        assert_eq!(self.memories().await.len(), texts.len());
    }
}

#[tokio::test]
async fn a_turn_that_read_a_shared_chat_asks_after_it_was_compacted() {
    let h = Harness::new().await;
    let shared = h.added(&COPIED).await;
    let own = h.chat_of(vec![asked("hi")]).await;
    // Each step is over the limit, and the turn is too long to keep as it is.
    h.model.prompt_tokens.store(900_000, Ordering::Relaxed);
    h.model
        .script(&[&read(shared), &store("one"), &store("two")], Then::Reply);

    h.say(own, &"own words ".repeat(10_000)).await;
    h.model.prompt_tokens.store(0, Ordering::Relaxed);

    let last = h.model.requests().into_iter().rev();
    let mut turns = last.filter(|request| request.tools.iter().any(|t| t.name == "chat_search"));
    let last = turns.next().expect("the turn's last request");
    assert!(!whole(&last).contains(MARK), "it is not compacted");
    h.asks_for_each(own, &["one", "two"]).await;
    // What the compacted turn still did went to the turn before it.
    h.say(own, "go on").await;
    assert_eq!(h.told_of(own).await, [true, true]);
}

/// How a server ends while a turn runs.
#[derive(Clone, Copy, Debug)]
enum End {
    Stops,
    Dies,
}

async fn asks_after_a_restart(end: End) {
    join_all([true, false].map(async |reads_shared| {
        let h = Harness::new().await;
        let shared = h.added(&COPIED).await;
        let own = h.chat_of(vec![asked("hi")]).await;
        let other = h.chat_of(vec![asked("OWN notes")]).await;
        let reads = if reads_shared { shared } else { other };
        h.steered_after_reading(own, reads).await;

        match end {
            End::Stops => h.app.shutdown().await,
            End::Dies => {
                h.model.script(&[], Then::Wait);
                h.model.until_it_waits().await;
            }
        }

        let h = h.stop().await.start().await;
        h.app.recover().await.expect("recovered");
        h.model.script(&[&store("one"), &store("two")], Then::Reply);
        let resumed = h.app.resume_cut_off().await.expect("it goes on");
        assert_eq!(resumed.len(), 1, "{end:?}");
        h.idle(own).await;

        if reads_shared {
            h.asks_for_each(own, &["one", "two"]).await;
        } else {
            assert_eq!(h.card(own).await, None);
            assert_eq!(h.memories().await.len(), 2);
        }

        let told = h.told_of(own).await;
        assert_eq!(told, [false, reads_shared, reads_shared], "{end:?}");
    }))
    .await;
}

#[tokio::test]
async fn a_turn_that_read_a_shared_chat_asks_after_the_server_stops() {
    asks_after_a_restart(End::Stops).await;
}

#[tokio::test]
async fn a_turn_that_read_a_shared_chat_asks_after_the_server_dies() {
    asks_after_a_restart(End::Dies).await;
}

impl Harness {
    /// Runs routine `id` now, with a model that makes `calls`, and waits for its end.
    pub(super) async fn run_routine(&self, chat: Uuid, id: &str, calls: &[&str]) {
        self.model.script(calls, Then::Reply);
        let run = RunCron { id: id.to_owned() };
        self.client().call(&run).await.expect("it runs");
        self.idle(chat).await;
    }

    /// For each turn of `chat`, oldest first, whether the apps are told that it can hold a
    /// shared chat. Both ways they read a chat say the same.
    async fn told_of(&self, chat: Uuid) -> Vec<bool> {
        let sync = SyncSession {
            id: chat,
            before: None,
            known: Vec::new(),
            turns: None,
        };
        let page = self.client().call(&sync).await.expect("the chat");
        let synced: Vec<bool> = page.turns.iter().map(|turn| turn.read_shared).collect();

        let page = self
            .client()
            .call(&GetUpdates {
                after: 0,
                slim: true,
            })
            .await;
        let updates = page.expect("the updates").updates;
        let mut openers: Vec<(i64, bool)> = updates
            .iter()
            .filter_map(|update| match update {
                Update::Message {
                    chat_id, message, ..
                } if *chat_id == chat => match &message.body {
                    MessageBody::User { turn, .. } | MessageBody::Scheduled { turn, .. } => {
                        Some((message.id, turn.read_shared))
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect();
        openers.sort_unstable();
        let updated: Vec<bool> = openers.into_iter().map(|(_, told)| told).collect();
        assert_eq!(synced, updated);
        synced
    }
}

#[tokio::test]
async fn work_left_after_reading_a_shared_chat_asks_and_wakes_a_marked_turn() {
    join_all([false, true].map(async |reads| {
        let h = Harness::new().await;
        let url = Some(h.apps.url().to_owned());
        let set = h.app.set_public_url(url, h.user.id()).await;
        set.expect("an address");
        let shared = h.added(&COPIED).await;
        let own = h.chat_of(vec![asked("hi")]).await;
        let work = json!({"note": "the build", "check_after_minutes": 60});
        let calls = match reads {
            true => format!("{}\nwake_me {work}", read(shared)),
            false => format!("wake_me {work}"),
        };
        h.say(own, &calls).await;

        let card = h.card(own).await;
        assert_eq!(card.is_some(), reads);

        if let Some((query, card)) = card {
            assert_eq!(card.action, "wait for work to end from a shared chat");
            assert_eq!(field(&card, "Note"), Some("the build"));
            assert!(h.user.list_crons().await.expect("the routines").is_empty());
            h.answer_card(own, &query, ApprovalDecision::Allow {}).await;
        }

        let requests = h.model.requests();
        let told = requests.iter().rev().find_map(|request| {
            let result = request.messages.last()?;
            result.content.contains("/wake-").then_some(&result.content)
        });
        let address = told.expect("the commands").split('"');
        let address = address.into_iter().find(|part| part.contains("/wake-"));
        let address = address.expect("the address").split('?').next();
        let called = Command::new("curl")
            .args(["-sSf", "-X", "POST", "--data-binary", "done"])
            .arg(address.expect("the address"))
            .output()
            .await
            .expect("curl runs");
        assert!(called.status.success(), "{called:?}");

        h.until(async || {
            let crons = h.user.list_crons().await.expect("the routines");
            crons.is_empty().then_some(())
        })
        .await;
        h.idle(own).await;
        let told = h.told_of(own).await;
        assert_eq!(told.last(), Some(&reads), "{told:?}");
    }))
    .await;
}

/// The user's Mac, linked to the server until it is dropped.
pub(super) struct Mac {
    link: Connection,
    /// Sends what the link still has to say.
    _endpoint: Endpoint,
    /// What the server asked it to do.
    asked: watch::Sender<Vec<Request>>,
    shows: Arc<Mutex<Shows>>,
}

/// What a test's Mac has on its screen, in its Chrome and in its command session.
pub(super) struct Shows {
    pub(super) window: Tree,
    pub(super) page: Page,
    /// What the session printed since the last read.
    pub(super) printed: String,
    /// The windows, the front one first.
    pub(super) windows: Vec<Window>,
    /// The user took over, so a step waits for them.
    pub(super) is_taken: bool,
    /// Ends what the command `render` left running.
    pub(super) ended: Arc<Notify>,
}

impl Default for Shows {
    fn default() -> Self {
        Self {
            window: Tree {
                app: "Notes".into(),
                window: Some("Plans".into()),
                text:
                    "window \"Plans\"\n  [1] button \"New\" @10,10\n  [2] button \"Delete\" @20,10\n  [3] text field \"Title\" (focused) @30,10"
                        .into(),
                elements: 3,
                truncated: false,
                table: None,
            },
            page: Page {
                tab: TabId(7),
                title: "Checkout".into(),
                url: "https://shop.example/pay".into(),
                text: "Total 10\n[1] button \"Pay\"\n[2] textbox \"Name\"".into(),
                truncated: false,
            },
            printed: String::new(),
            windows: Vec::new(),
            is_taken: false,
            ended: Arc::default(),
        }
    }
}

impl Shows {
    /// The page with only the element that `selector` names by its number.
    fn found(&self, selector: &str) -> Page {
        let number: String = selector.chars().filter(char::is_ascii_digit).collect();
        let is_it = |line: &&str| line.starts_with(&format!("[{number}]"));
        let found: Vec<&str> = self.page.text.lines().filter(is_it).collect();
        Page {
            text: match found.is_empty() {
                true => format!("Nothing on the page matches {selector}."),
                false => found.join("\n"),
            },
            ..self.page.clone()
        }
    }
}

impl Mac {
    pub(super) fn asked(&self) -> Vec<Request> {
        self.asked.borrow().clone()
    }

    /// Changes what the Mac shows.
    pub(super) fn change(&self, change: impl FnOnce(&mut Shows)) {
        change(&mut self.shows.lock().expect("what it shows"));
    }
}

impl Shows {
    fn answer(&mut self, request: &Request) -> Reply {
        match request {
            Request::Tree { .. } => Reply::Tree(self.window.clone()),
            Request::Windows {} => Reply::Windows {
                windows: self.windows.clone(),
            },
            Request::Type { .. } if self.is_taken => Reply::Holding { held: Held::Paused },
            Request::BrowserRead { .. } => Reply::Page(self.page.clone()),
            Request::BrowserFind { selector, .. } => Reply::Page(self.found(selector)),
            Request::RunCommand { command, .. } => Reply::Ran(CommandRun {
                exit_code: Some(0),
                stdout: "RAN".into(),
                stderr: String::new(),
                timed_out: false,
                watch: (command == "render").then_some(1),
            }),
            Request::StartSession { .. } => Reply::Session(SessionRead {
                session: 1,
                output: "READY".into(),
                running: true,
                exit_code: None,
                watch: None,
            }),
            Request::ReadSession { .. } | Request::WriteSession { .. } => {
                Reply::Session(SessionRead {
                    session: 1,
                    output: mem::take(&mut self.printed),
                    running: true,
                    exit_code: None,
                    watch: None,
                })
            }
            Request::McpCall {
                tool,
                arguments_json,
                ..
            } => Reply::McpResult {
                content: vec![LocalMcpContent::Text(format!(
                    "LOCAL {tool} {arguments_json}"
                ))],
                is_error: false,
            },
            _ => Reply::Done {
                detail: String::new(),
            },
        }
    }
}

/// Answers each request on `link` by what the Mac `shows`, and keeps it in `asked`.
async fn serve(link: Connection, asked: watch::Sender<Vec<Request>>, shows: Arc<Mutex<Shows>>) {
    while let Ok((mut send, mut recv)) = link.accept_bi().await {
        while let Ok(Some(request)) = read_frame::<Request>(&mut recv).await {
            // Answered once it ends, while the other requests go on.
            if matches!(request, Request::AwaitCommand { .. }) {
                let ended = shows.lock().expect("what it shows").ended.clone();
                tokio::spawn(async move {
                    ended.notified().await;
                    let done = Reply::Done {
                        detail: String::new(),
                    };
                    // The test may be over.
                    let _ = write_frame(&mut send, &done).await;
                });
                break;
            }

            let reply = shows.lock().expect("what it shows").answer(&request);

            // One that waits is not done, and goes once the server asks for something else.
            if !matches!(reply, Reply::Holding { .. }) {
                asked.send_modify(|asked| asked.push(request));
            }

            if write_frame(&mut send, &reply).await.is_err() {
                break;
            }
        }
    }
}

impl Harness {
    /// Links the user's Mac, which allows everything.
    pub(super) async fn link_mac(&self) -> Mac {
        let mac = Endpoint::builder(presets::Minimal).secret_key(phone());
        let mac = mac.bind().await.expect("the Mac binds");
        let link = mac.connect(self.endpoint().addr(), DESKTOP_ALPN).await;
        let link = link.expect("the Mac links");
        let mut pushes = link.open_uni().await.expect("a stream");
        let access = Push::Access(Access::ALL);
        write_frame(&mut pushes, &access).await.expect("it is told");
        pushes.finish().expect("the stream ends");
        let asked = watch::Sender::default();
        let shows = Arc::<Mutex<Shows>>::default();
        tokio::spawn(serve(link.clone(), asked.clone(), shows.clone()));
        Mac {
            shows,
            link,
            _endpoint: mac,
            asked,
        }
    }

    /// How many runs wait for the user.
    async fn waits(&self) -> i64 {
        let mut db = self.db.connection().await.expect("a connection");
        let waits = sqlx::query_scalar("SELECT count(*) FROM routine_waits");
        waits.fetch_one(&mut db).await.expect("the waits")
    }

    /// Sets up a routine in `chat` and returns its ID.
    pub(super) async fn routine(&self, chat: Uuid) -> String {
        let cron = json!({"schedule": "0 9 * * *", "task": "the task"});
        self.say(chat, &format!("cron_create {cron}")).await;

        if let Some((query, _)) = self.card(chat).await {
            self.answer_card(chat, &query, ApprovalDecision::Allow {})
                .await;
        }

        let crons = self.user.list_crons().await.expect("the routines");
        crons.last().expect("the routine").id.clone()
    }
}

fn wait_for_mac(left: &str) -> String {
    let arguments = json!({"until": "mac_connected", "left_to_do": left});
    format!("wait_for_user {arguments}")
}

#[tokio::test]
async fn a_routine_deleted_while_its_card_waited_leaves_nothing() {
    let h = Harness::new().await;
    let shared = h.added(&COPIED).await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let id = h.routine(own).await;
    h.model
        .script(&[&read(shared), &wait_for_mac("save it")], Then::Reply);
    let run = RunCron { id: id.clone() };
    h.client().call(&run).await.expect("it runs");
    h.idle(own).await;
    let (query, _) = h.card(own).await.expect("a card");
    let delete = DeleteCron { id };
    h.client().call(&delete).await.expect("it is deleted");
    h.answer_card(own, &query, ApprovalDecision::Allow {}).await;
    // The allowed turn asks the model once more. Count its requests after that.
    h.idle(own).await;
    assert_eq!(h.waits().await, 1);

    let turns = h.model.requests().len();
    let _mac = h.link_mac().await;
    timeout(WAIT, async {
        while h.waits().await > 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the wait is dropped");

    // A wait goes only once its run started, or without one.
    let active = ActiveRun { session_id: own };
    let run = h.client().call(&active).await.expect("the run");
    assert_eq!(run, None);
    assert_eq!(h.model.requests().len(), turns);
}

impl Harness {
    /// What the last tool said that a turn called.
    pub(super) fn last_result(&self) -> String {
        let requests = self.model.requests();
        let mut results = requests.iter().rev().filter_map(|request| {
            let last = request.messages.last()?;
            (last.role == Role::Tool && !is_keeper(request)).then(|| last.content.clone())
        });
        results.next().expect("a result")
    }
}

#[tokio::test]
async fn local_desktop_mcp_runs_over_the_link_without_saving_anything_on_the_server() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let push = Push::LocalMcp(vec![LocalMcpServer {
        id: "mcp_local--local-notes".into(),
        name: "Local notes".into(),
        instructions: None,
        level: PermissionLevel::Ask {},
        allowed: Vec::new(),
        tools: vec![
            LocalMcpTool {
                name: "search_notes".into(),
                description: "Searches local notes".into(),
                input_schema_json: r#"{"type":"object","properties":{"query":{"type":"string"}}}"#
                    .into(),
                read_only: true,
                destructive: false,
            },
            LocalMcpTool {
                name: "add_note".into(),
                description: "Adds a local note".into(),
                input_schema_json: r#"{"type":"object","properties":{"title":{"type":"string"}}}"#
                    .into(),
                read_only: false,
                destructive: false,
            },
        ],
    }]);
    let mut stream = mac.link.open_uni().await.expect("a push stream");
    write_frame(&mut stream, &push)
        .await
        .expect("local MCPs pushed");
    stream.finish().expect("push stream ends");

    h.until(async || {
        let offered = h.user.mcp_tools().await;
        offered
            .tools
            .iter()
            .any(|tool| tool.name() == "MCP_LOCAL--LOCAL-NOTES_ADD_NOTE")
            .then_some(())
    })
    .await;

    let chat = h.chat_of(vec![asked("hi")]).await;
    h.say(
        chat,
        r#"MCP_LOCAL--LOCAL-NOTES_SEARCH_NOTES {"query":"tea"}"#,
    )
    .await;
    assert_eq!(h.card(chat).await, None);
    assert!(mac.asked().iter().any(|request| matches!(
        request,
        Request::McpCall { server, tool, .. }
            if server == "mcp_local--local-notes" && tool == "search_notes"
    )));

    h.say(
        chat,
        r#"MCP_LOCAL--LOCAL-NOTES_ADD_NOTE {"title":"Buy tea"}"#,
    )
    .await;
    let (query, card) = h.card(chat).await.expect("acting tool asks first");
    assert_eq!(card.app, "Local notes");
    h.answer_card(chat, &query, ApprovalDecision::Always {})
        .await;

    let asked_requests = mac.asked();
    assert!(asked_requests.iter().any(|request| matches!(
        request,
        Request::AllowLocalMcpTool { server, tool }
            if server == "mcp_local--local-notes" && tool == "MCP_LOCAL--LOCAL-NOTES_ADD_NOTE"
    )));
    assert!(asked_requests.iter().any(|request| matches!(
        request,
        Request::McpCall { server, tool, .. }
            if server == "mcp_local--local-notes" && tool == "add_note"
    )));

    let mut db = h.db.connection().await.expect("a connection");
    let saved_servers: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mcp_servers WHERE name LIKE 'mcp_local--%'")
            .fetch_one(&mut db)
            .await
            .expect("mcp_servers count");
    let saved_perms: i64 =
        sqlx::query_scalar("SELECT count(*) FROM app_permissions WHERE app LIKE 'mcp_local--%'")
            .fetch_one(&mut db)
            .await
            .expect("app_permissions count");
    assert_eq!(saved_servers, 0);
    assert_eq!(saved_perms, 0);

    mac.link.close(0u32.into(), b"closed");
    h.until(async || {
        let offered = h.user.mcp_tools().await;
        (!offered
            .tools
            .iter()
            .any(|tool| tool.name().starts_with("MCP_LOCAL--")))
        .then_some(())
    })
    .await;
}

#[tokio::test]
async fn a_webhook_post_in_a_chat_leaves_its_runs_as_they_were() {
    let h = Harness::new().await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let made = h
        .client()
        .call(&CreateWebhook {
            name: "Alerts".into(),
            custom_domain: None,
            secret: None,
            generate_secret: false,
            prompt: None,
            chat_id: Some(own.to_string()),
            post: Some(WebhookPost::SameChat),
            bot_id: None,
        })
        .await
        .expect("the webhook is made")
        .webhook;
    let path = &made.url[made.url.find("/webhooks/").expect("a webhook path")..];
    let url = format!("{}{path}", h.apps.url());

    // A call arrives while a card waits in the chat.
    h.say(own, r#"webhook_create {"name": "Second"}"#).await;
    let (query, _) = h.card(own).await.expect("a card");
    let _ = thingy_proto::https::crypto_provider().install_default();
    let posted = reqwest::Client::new()
        .post(&url)
        .body("**down**")
        .send()
        .await;
    assert_eq!(posted.expect("an answer").status(), 202);
    h.answer_card(own, &query, ApprovalDecision::Allow {}).await;

    // The reply after the answer goes to the card's turn, not to the posted one.
    let sync = SyncSession {
        id: own,
        before: None,
        turns: None,
        known: Vec::new(),
    };
    let page = h.client().call(&sync).await.expect("the chat");
    let posted: Vec<_> = page.turns.iter().filter(|turn| turn.copied).collect();
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0].entries.as_ref().map(Vec::len), Some(2));

    // The web app tells a post by this: no model made the reply after the webhook's line.
    let history = h.history(own).await;
    let line = history.iter().position(
        |entry| matches!(entry, HistoryEntry::Scheduled { label, .. } if label == "Alerts"),
    );
    assert!(matches!(
        &history[line.expect("the webhook's line") + 1],
        HistoryEntry::Assistant { content, model, tools, .. }
            if content == "**down**" && model.is_empty() && tools.is_empty()
    ));

    // The post is no text of another person: a later turn saves without a card.
    h.say(own, &store("one")).await;
    assert!(h.card(own).await.is_none());
    assert_eq!(h.memories().await.len(), 1);
}
