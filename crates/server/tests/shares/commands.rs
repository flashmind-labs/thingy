//! What the assistant may do in a run that another person's text can speak
//! through: commands and steps on a device wait for the user's OK there, and
//! nowhere else. A run that an outside event started keeps nothing by itself.

use super::{
    Harness, Then,
    added::{COPIED, whole},
    asked,
    asks::{field, read, store},
    message,
};
use futures::future::join_all;
use serde_json::json;
use thingy_server::{
    app::{Draws, Message},
    protocol::{
        AddSecret, AnswerApproval, Approval, ApprovalDecision, DeleteSession, DeviceKind,
        DeviceQuery, Event as StreamEvent, ListSecretAllows, RunEvent, SecretText, client::Replies,
        desktop::Request,
    },
};
use uuid::Uuid;

pub(super) fn command(command: &str) -> String {
    format!(
        "run_command {}",
        json!({"command": command, "device": "mac"})
    )
}

pub(super) fn commands(asked: &[Request]) -> Vec<&str> {
    let commands = asked.iter().filter_map(|request| match request {
        Request::RunCommand { command, .. } => Some(command.as_str()),
        _ => None,
    });
    commands.collect()
}

/// What the user typed in `chat`.
fn typed(chat: Uuid) -> Message {
    Message {
        session_id: chat,
        request_id: Uuid::new_v4(),
        message: "do it".into(),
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
        origin: DeviceKind::Desktop {},
        platform: None,
        draws: Draws::default(),
        handed: None,
        sight: None,
        resumed: false,
        untrusted: false,
        read_shared: false,
    }
}

/// The chats where a turn that makes `calls` has another person's text: the shared chat itself,
/// and one of the user's that reads it first.
pub(super) async fn chats(h: &Harness) -> [(Uuid, Vec<String>); 2] {
    let shared = h.added(&COPIED).await;
    let own = h.chat_of(vec![asked("hi")]).await;
    [(shared, Vec::new()), (own, vec![read(shared)])]
}

impl Harness {
    /// A turn in `chat` with a model that makes `calls`. Its cards that wait while it runs get
    /// `decision`. Returns them.
    pub(super) async fn answering(
        &self,
        chat: Uuid,
        calls: &[&str],
        decision: ApprovalDecision,
    ) -> Vec<Approval> {
        self.answering_after(chat, calls, decision, || {}).await
    }

    /// [`Self::answering`], with `meanwhile` while each card waits.
    pub(super) async fn answering_after(
        &self,
        chat: Uuid,
        calls: &[&str],
        decision: ApprovalDecision,
        meanwhile: impl Fn(),
    ) -> Vec<Approval> {
        self.model.script(calls, Then::Reply);
        let client = self.client();
        let message = message(chat, "do it", Vec::new());
        let events = client.stream(&message).await.expect("the chat starts");
        self.answer_each(chat, events, decision, meanwhile).await
    }

    /// Gives the cards that wait while the run of `events` goes on `decision`. Returns them.
    pub(super) async fn answer_each(
        &self,
        chat: Uuid,
        mut events: Replies<StreamEvent>,
        decision: ApprovalDecision,
        meanwhile: impl Fn(),
    ) -> Vec<Approval> {
        let client = self.client();
        let mut cards = Vec::new();

        while let Some(event) = events.next().await.expect("the stream reads") {
            let RunEvent::DeviceQuery {
                query_id,
                query: DeviceQuery::Approve { approval },
            } = event.event
            else {
                continue;
            };

            // One that ends the run is answered in the chat.
            if !query_id.contains("::") {
                continue;
            }

            cards.push(approval);
            meanwhile();
            let answer = AnswerApproval {
                session_id: chat,
                query_id,
                decision,
                for_session: false,
                secrets: false,
                choices: false,
                browser: false,
                trips: false,
                openui_charts: false,
            };
            client.call(&answer).await.expect("answered");
        }

        cards
    }

    /// The tools that the last request of a turn offers.
    pub(super) fn offered(&self) -> Vec<String> {
        let requests = self.model.requests();
        let mut turns = requests.iter().rev().filter(|request| {
            let mut tools = request.tools.iter();
            tools.any(|tool| tool.name == "chat_search")
        });
        let last = turns.next().expect("a turn");
        last.tools.iter().map(|tool| tool.name.clone()).collect()
    }

    /// A turn in `chat` that the user writes on their phone, with a model that makes `calls`.
    pub(super) async fn on_the_phone(&self, chat: Uuid, calls: &[&str]) {
        self.model.script(calls, Then::Reply);
        let message = Message {
            origin: DeviceKind::Phone {},
            ..typed(chat)
        };
        let sent = self.app.submit(&self.user, message).await;
        sent.expect("it runs");
        self.idle(chat).await;
    }

    /// Runs routine `id` in `chat` on an event, whose text anyone can write.
    pub(super) async fn run_on_event(&self, chat: Uuid, id: &str, calls: &[&str]) {
        self.model.script(calls, Then::Reply);
        let run = Message {
            message: "the task and the event".into(),
            cron_id: Some(id.to_owned()),
            scheduled: Some("Check".into()),
            untrusted: true,
            origin: DeviceKind::Phone {},
            ..typed(chat)
        };
        self.app.submit(&self.user, run).await.expect("it runs");
        self.idle(chat).await;
    }
}

#[tokio::test]
async fn commands_ask_each_time_where_a_shared_chat_can_speak() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;

    for (chat, first) in chats(&h).await {
        let before = commands(&mac.asked()).len();
        let hidden = command("echo one\u{202E}");
        let mut calls: Vec<&str> = first.iter().map(String::as_str).collect();
        let next = command("echo two");
        calls.extend([hidden.as_str(), next.as_str()]);
        h.model.script(&calls, Then::Reply);
        h.say(chat, "do it").await;

        let (query, card) = h.card(chat).await.expect("a card");
        assert_eq!(card.app, "Commands");
        assert_eq!(card.action, "run a command from a shared chat");
        assert_eq!(field(&card, "Command"), Some("echo one<U+202E>"));
        assert!(field(&card, "Where").is_some_and(|place| place.starts_with("On ")));
        assert!(field(&card, "Why").is_some());
        assert_eq!(commands(&mac.asked()).len(), before);

        // Always allows the one command: the next asks again, and a no runs nothing.
        h.answer_card(chat, &query, ApprovalDecision::Always {})
            .await;
        assert_eq!(commands(&mac.asked()).len(), before + 1);
        let (query, card) = h.card(chat).await.expect("a card for the next");
        assert_eq!(field(&card, "Command"), Some("echo two"));
        h.answer_card(chat, &query, ApprovalDecision::Deny {}).await;
        assert_eq!(commands(&mac.asked()).len(), before + 1);
    }
}

#[tokio::test]
async fn a_command_session_asks_to_start_and_for_each_input() {
    let h = Harness::new().await;
    let _mac = h.link_mac().await;
    let (chat, _) = chats(&h).await[0].clone();
    let start = json!({"command": "python3", "device": "mac", "interactive": true});
    let session = |action: &str| {
        let arguments = json!({"session": "mac-1", "action": action, "text": "print(1)"});
        format!("command_session {arguments}")
    };
    let (start, reads, writes) = (
        format!("run_command {start}"),
        session("read"),
        session("write"),
    );

    h.model
        .script(&[&start, &reads, &writes, &writes], Then::Reply);
    h.say(chat, "do it").await;
    let (query, card) = h.card(chat).await.expect("a card to start");
    assert_eq!(field(&card, "Command"), Some("python3"));
    h.answer_card(chat, &query, ApprovalDecision::Allow {})
        .await;

    for _ in 0..2 {
        let (query, card) = h.card(chat).await.expect("a card for the input");
        assert_eq!(
            card.action,
            "type into a running command from a shared chat"
        );
        assert_eq!(field(&card, "Text"), Some("print(1)"));
        assert_eq!(field(&card, "Into"), Some("python3"));
        h.answer_card(chat, &query, ApprovalDecision::Allow {})
            .await;
    }

    assert_eq!(h.card(chat).await, None);
}

#[tokio::test]
async fn commands_never_ask_in_an_ordinary_chat() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    h.added(&COPIED).await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let other = h.chat_of(vec![asked("OWN notes")]).await;
    let agent = json!({"title": "It", "task": command("echo agent")});
    let click = r#"chrome_click {"tab":1,"element":1}"#;

    let cards = h
        .answering(
            own,
            &[
                &read(other),
                &command("echo own"),
                &format!("spawn_agent {agent}"),
                click,
            ],
            ApprovalDecision::Deny {},
        )
        .await;

    assert_eq!(cards, []);
    assert_eq!(h.card(own).await, None);
    assert_eq!(commands(&mac.asked()), ["echo own", "echo agent"]);
    let clicked = |request: &Request| matches!(request, Request::BrowserClick { .. });
    assert!(mac.asked().iter().any(clicked));
}

#[tokio::test]
async fn agents_bots_and_scripts_of_a_shared_chat_ask_for_their_commands() {
    others_ask(0).await;
}

#[tokio::test]
async fn agents_bots_and_scripts_of_a_run_that_read_a_shared_chat_ask_too() {
    others_ask(1).await;
}

/// Has an agent, a bot and a script run a command in the chat `which` of [`chats`].
async fn others_ask(which: usize) {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let bot = json!({"name": "Helper", "description": "D", "instructions": "I", "builtin_tools": ["shell"]});
    let home = h.chat_of(vec![asked("hi")]).await;
    h.say(home, &format!("bot_create {bot}")).await;

    let (chat, first) = chats(&h).await[which].clone();
    let agent = json!({"title": "It", "task": command("echo agent")});
    let bot = json!({"bot": "Helper", "task": command("echo bot")});
    let code = "await tools.run_command({ command: 'echo script', device: 'mac' });";

    for (call, runs) in [
        (format!("spawn_agent {agent}"), "echo agent"),
        (format!("bot_call {bot}"), "echo bot"),
        (format!("js {}", json!({ "code": code })), "echo script"),
    ] {
        let mut calls: Vec<&str> = first.iter().map(String::as_str).collect();
        calls.push(&call);

        // Always was for the one command, so the next still asks.
        for decision in [ApprovalDecision::Always {}, ApprovalDecision::Deny {}] {
            let cards = h.answering(chat, &calls, decision).await;
            assert_eq!(cards.len(), 1, "{call}: {cards:?}");
            assert_eq!(field(&cards[0], "Command"), Some(runs));
            assert!(cards[0].action.ends_with(" from a shared chat"));
            let asked = mac.asked();
            let mut done = commands(&asked);
            done.retain(|command| *command == runs);
            assert_eq!(done.len(), 1, "{call}");
        }
    }
}

#[tokio::test]
async fn a_yes_to_a_command_allows_its_secret_once() {
    let h = Harness::new().await;
    let _mac = h.link_mac().await;
    let secret = AddSecret {
        name: "TEST_TOKEN".into(),
        value: SecretText::new("a-test-value"),
        hosts: vec!["api.example.com".into()],
    };
    h.client().call(&secret).await.expect("the secret");
    let (chat, _) = chats(&h).await[0].clone();
    let arguments = json!({"command": "x", "device": "mac", "secrets": ["TEST_TOKEN"]});
    h.model
        .script(&[&format!("run_command {arguments}")], Then::Reply);
    h.say(chat, "do it").await;

    let (query, card) = h.card(chat).await.expect("a card");
    let secrets = field(&card, "Secrets").expect("the secrets");
    assert!(secrets.contains("TEST_TOKEN"));
    h.answer_card(chat, &query, ApprovalDecision::Always {})
        .await;

    let allows = h.client().call(&ListSecretAllows {}).await;
    assert!(allows.expect("the allows").is_empty());
}

#[tokio::test]
async fn files_saved_on_a_device_ask() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let save = json!({"source": {"text": "TEXT"}, "name": "a.sh", "to": {"device": "mac", "path": "~/a.sh"}});
    h.model.script(&[&format!("send_file {save}")], Then::Reply);
    h.say(shared, "do it").await;
    let (query, card) = h.card(shared).await.expect("a card");
    assert_eq!(card.action, "save a file from a shared chat");
    assert!(field(&card, "Source").is_some_and(|source| source.contains("TEXT")));
    h.answer_card(shared, &query, ApprovalDecision::Always {})
        .await;
    let saves = |request: &Request| matches!(request, Request::SaveFile { .. });
    assert_eq!(
        mac.asked().iter().filter(|request| saves(request)).count(),
        1
    );

    // Always was for the one save: elsewhere the usual card shows.
    let own = h.chat_of(vec![asked("hi")]).await;
    h.model.script(&[&format!("send_file {save}")], Then::Reply);
    h.say(own, "do it").await;
    let (_, card) = h.card(own).await.expect("the usual card");
    assert_eq!(card.action, "save a file");

    // Sending the user a file in the chat is no save. The next save asks again.
    let send = json!({"source": {"text": "TEXT"}, "name": "a.txt"});
    let send = format!("send_file {send}");
    h.model
        .script(&[&send, &format!("send_file {save}")], Then::Reply);
    h.say(shared, "again").await;
    let (query, _) = h.card(shared).await.expect("a card again");
    h.answer_card(shared, &query, ApprovalDecision::Deny {})
        .await;
}

#[tokio::test]
async fn an_event_keeps_nothing_and_still_reads() {
    let h = Harness::new().await;
    let own = h.chat_of(vec![asked("hi")]).await;
    h.say(own, &store("The user likes tea")).await;

    h.wake(
        own,
        &[
            &store("one"),
            r#"habit {"action":"create","habit":"one"}"#,
            r#"skill {"action":"list"}"#,
            "notify_user {}",
        ],
    )
    .await;

    assert_eq!(h.card(own).await, None);
    assert_eq!(h.memories().await, ["The user likes tea"]);
    let offered = h.offered();
    for gone in [
        "place_save",
        "dashboard_save",
        "dashboard_delete",
        "document_index",
        "cron_create",
        "bot_create",
        "set_alarm",
        "open_app",
        "open_maps",
    ] {
        assert!(!offered.iter().any(|tool| tool == gone), "{gone}");
    }
    for kept in ["memory", "skill", "habit", "place_list"] {
        assert!(offered.iter().any(|tool| tool == kept), "{kept}");
    }

    // The next turn of the user's is as ever.
    h.model.script(&[], Then::Reply);
    h.say(own, &store("The user likes coffee")).await;
    assert_eq!(h.memories().await.len(), 2);
}

#[tokio::test]
async fn a_routine_that_saves_on_an_event_asks_and_then_goes_on_with_reading_tools() {
    let h = Harness::new().await;
    let _mac = h.link_mac().await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let id = h.routine(own).await;
    h.run_on_event(own, &id, &[&store("one"), &store("two")])
        .await;

    for text in ["one", "two"] {
        let (query, card) = h.card(own).await.expect("a card");
        assert_eq!(card.action, "save a memory from an outside event");
        assert_eq!(field(&card, "Content"), Some(text));
        assert!(field(&card, "Why").is_some_and(|why| why.contains("event")));
        h.answer_card(own, &query, ApprovalDecision::Always {})
            .await;
        assert!(h.memories().await.contains(&text.to_owned()));
        // The answer does not make its text the user's.
        assert!(!h.offered().iter().any(|tool| tool == "run_command"));
    }

    // What the user writes next is a turn of their own.
    h.model.script(&[&store("three")], Then::Reply);
    h.say(own, "go on").await;
    assert_eq!(h.card(own).await, None);
    assert_eq!(h.memories().await.len(), 3);
    assert!(h.offered().iter().any(|tool| tool == "run_command"));
}

#[tokio::test]
async fn a_routine_keeps_the_mark_on_its_notes_without_its_chat() {
    join_all([false, true].map(async |reads_shared| {
        let h = Harness::new().await;
        let shared = h.added(&COPIED).await;
        let other = h.chat_of(vec![asked("OWN notes")]).await;
        let own = h.chat_of(vec![asked("hi")]).await;
        let id = h.routine(own).await;
        let reads = read(if reads_shared { shared } else { other });
        h.run_routine(own, &id, &[&reads]).await;

        let delete = DeleteSession {
            id: own.to_string(),
        };
        h.client().call(&delete).await.expect("deleted");
        h.model.script(&["cron_list {}"], Then::Reply);
        h.say(other, "list them").await;

        let listed = h.last_result();
        assert!(listed.contains("completed"), "{listed}");
        assert_eq!(listed.contains("Enjoy"), !reads_shared, "{listed}");
    }))
    .await;
}

#[tokio::test]
async fn a_routine_asks_before_a_command_and_runs_it_on_the_answer() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let (_, own) = {
        let [shared, own] = chats(&h).await;
        (shared, own)
    };
    let (chat, first) = own;
    let id = h.routine(chat).await;
    h.run_routine(chat, &id, &[&first[0], &command("echo one")])
        .await;
    assert_eq!(commands(&mac.asked()), Vec::<&str>::new());

    let (query, _) = h.card(chat).await.expect("a card");
    h.answer_card(chat, &query, ApprovalDecision::Allow {})
        .await;

    assert_eq!(commands(&mac.asked()), ["echo one"]);
    let requests = h.model.requests();
    assert!(
        requests
            .iter()
            .any(|request| whole(request).contains("RAN"))
    );
}

#[tokio::test]
async fn what_is_said_in_a_shared_chat_goes_to_the_assistant_with_its_cards() {
    // So does what is said where such a chat was read. Elsewhere a faster model acts on the Mac
    // by itself.
    join_all(["own", "shared", "read"].map(async |which| {
        let h = Harness::new().await;
        let _mac = h.link_mac().await;
        let shared = h.added(&COPIED).await;
        let own = h.chat_of(vec![asked("hi")]).await;
        let chat = if which == "shared" { shared } else { own };

        if which == "read" {
            h.model.script(&[&read(shared)], Then::Reply);
            h.say(own, "read it").await;
        }

        let before = h.model.requests().len();
        let spoken = Message {
            spoken: true,
            ..typed(chat)
        };

        h.app.submit(&h.user, spoken).await.expect("it runs");
        h.idle(chat).await;

        let requests = h.model.requests();
        let first = requests.get(before).expect("a request");
        let assistant = first.tools.iter().any(|tool| tool.name == "chat_search");
        assert_eq!(assistant, which != "own", "{which}");
    }))
    .await;
}
