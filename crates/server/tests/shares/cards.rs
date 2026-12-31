//! What the card of a call says where another person's text can speak through a
//! run, and what a yes to it covers: that call, once.

use super::{
    Harness, Setup, Then,
    added::{COPIED, whole},
    asked,
    asks::{Mac, Shows, field, read, store},
    commands::{chats, command, commands},
};
use flashmind::types::Role;
use futures::future::join_all;
use serde_json::{Value, json};
use std::{os::unix::fs::PermissionsExt, path::Path, sync::atomic::Ordering, time::Duration};
use tempfile::TempDir;
use thingy_server::{
    browser::BrowserHost,
    protocol::{
        AddSecret, AnswerApproval, Approval, ApprovalDecision, DeleteTurn, GetEvents, HistoryEntry,
        ListSecretAllows, SecretText, ServerServiceKey, SetOnePassword, SetServerKey,
        desktop::{Request, Window},
    },
};
use uuid::Uuid;

pub(super) const ALLOW: ApprovalDecision = ApprovalDecision::Allow {};
pub(super) const DENY: ApprovalDecision = ApprovalDecision::Deny {};

impl Harness {
    /// The command that the card in `chat` shows, once it is answered with `decision`.
    async fn answered(&self, chat: Uuid, decision: ApprovalDecision) -> String {
        let (query, card) = self.card(chat).await.expect("a card");
        self.answer_card(chat, &query, decision).await;
        field(&card, "Command").expect("a command").to_owned()
    }

    /// The card of the one call `tool` with `arguments` in `chat`, which is then refused.
    pub(super) async fn card_of(&self, chat: Uuid, tool: &str, arguments: Value) -> Approval {
        self.model
            .script(&[&format!("{tool} {arguments}")], Then::Reply);
        self.say(chat, "do it").await;
        let (query, card) = self.card(chat).await.expect("a card");
        self.answer_card(chat, &query, DENY).await;
        card
    }

    /// Allows the card `query` in `chat`. The cards that wait while the run goes on from there
    /// get `decision`. Returns them.
    pub(super) async fn go_on(
        &self,
        chat: Uuid,
        query: String,
        decision: ApprovalDecision,
    ) -> Vec<Approval> {
        let answer = AnswerApproval {
            session_id: chat,
            query_id: query,
            decision: ALLOW,
            for_session: false,
            secrets: false,
            choices: false,
            browser: false,
            trips: false,
            openui: false,
        };
        let client = self.client();
        let run = client.call(&answer).await.expect("answered");
        let get = GetEvents {
            run_id: run.id,
            after: 0,
            progress: false,
            secrets: false,
            choices: false,
            agents: false,
            read_shared: true,
            tool_arguments: false,
        };
        let events = client.stream(&get).await.expect("the run");
        self.answer_each(chat, events, decision, || {}).await
    }

    async fn has_routine(&self, id: &str) -> bool {
        let routines = self.user.list_crons().await.expect("the routines");
        routines.iter().any(|routine| routine.id == id)
    }
}

/// Every label of `card` that is `label`.
fn labels(card: &Approval, label: &str) -> usize {
    let fields = card.fields.iter();
    fields.filter(|field| field.label == label).count()
}

/// A call with `arguments` that a script or an agent makes.
pub(super) fn within(tool: &str, arguments: Value) -> String {
    format!("{tool} {arguments}")
}

#[tokio::test]
async fn a_yes_covers_one_call_when_the_model_repeats_its_id() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    h.model.repeats_ids.store(true, Ordering::Relaxed);

    for (chat, first) in chats(&h).await {
        let before = commands(&mac.asked()).len();
        let (one, two) = (command("echo one"), command("echo two"));
        let mut calls: Vec<&str> = first.iter().map(String::as_str).collect();
        calls.extend([one.as_str(), two.as_str(), one.as_str()]);
        h.model.script(&calls, Then::Reply);
        h.say(chat, "do it").await;

        // The last is the first again, and that yes is used up.
        for (runs, done) in [("echo one", 1), ("echo two", 2), ("echo one", 3)] {
            assert_eq!(h.answered(chat, ALLOW).await, runs);
            assert_eq!(commands(&mac.asked()).len(), before + done);
        }

        assert_eq!(h.card(chat).await, None);
    }
}

#[tokio::test]
async fn a_yes_after_a_restart_covers_one_call() {
    let h = Harness::new().await;
    let shared = h.added(&COPIED).await;
    let mac = h.link_mac().await;
    h.model.repeats_ids.store(true, Ordering::Relaxed);
    h.model.script(&[&command("echo one")], Then::Reply);
    h.say(shared, "do it").await;
    drop(mac);

    let h = h.stop().await.start().await;
    let mac = h.link_mac().await;
    h.model.repeats_ids.store(true, Ordering::Relaxed);
    h.model.script(&[&command("echo two")], Then::Reply);

    assert_eq!(h.answered(shared, ALLOW).await, "echo one");
    assert_eq!(commands(&mac.asked()), ["echo one"]);
    assert_eq!(h.answered(shared, DENY).await, "echo two");
    assert_eq!(commands(&mac.asked()), ["echo one"]);
}

#[tokio::test]
async fn of_two_calls_with_one_id_in_a_reply_only_the_one_on_the_card_runs() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    h.model.repeats_ids.store(true, Ordering::Relaxed);
    let both = [command("echo one"), command("echo two")].join("\n");
    h.model.script(&[&both], Then::Reply);
    h.say(shared, "do it").await;

    assert_eq!(h.answered(shared, ALLOW).await, "echo one");

    // An answer goes to an ID, so the other gets no card that nobody could answer.
    assert_eq!(h.card(shared).await, None);
    assert_eq!(commands(&mac.asked()), ["echo one"]);
}

#[tokio::test]
async fn a_yes_covers_one_call_of_an_agent_a_bot_and_a_script() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let bot = json!({"name": "Helper", "description": "D", "instructions": "I", "builtin_tools": ["shell"]});
    let home = h.chat_of(vec![asked("hi")]).await;
    h.say(home, &format!("bot_create {bot}")).await;
    h.model.repeats_ids.store(true, Ordering::Relaxed);
    let task = [command("echo one"), command("echo two")].join("\n");
    let script = |runs: &str| {
        let code = format!("await tools.run_command({{ command: '{runs}', device: 'mac' }});");
        within("js", json!({ "code": code }))
    };

    for calls in [
        vec![within("spawn_agent", json!({"title": "It", "task": task}))],
        vec![within("bot_call", json!({"bot": "Helper", "task": task}))],
        vec![script("echo one"), script("echo two")],
    ] {
        let before = commands(&mac.asked()).len();
        let calls: Vec<&str> = calls.iter().map(String::as_str).collect();
        let cards = h.answering(shared, &calls, ALLOW).await;
        let shown: Vec<_> = cards.iter().map(|card| field(card, "Command")).collect();
        assert_eq!(shown, [Some("echo one"), Some("echo two")], "{calls:?}");
        assert_eq!(commands(&mac.asked()).len(), before + 2);
    }
}

#[tokio::test]
async fn a_yes_to_an_agents_command_covers_its_secret_and_keeps_nothing() {
    let h = Harness::new().await;
    let _mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let bot = json!({"name": "Helper", "description": "D", "instructions": "I", "builtin_tools": ["shell"]});
    let home = h.chat_of(vec![asked("hi")]).await;
    h.say(home, &format!("bot_create {bot}")).await;
    let secret = AddSecret {
        name: "TEST_TOKEN".into(),
        value: SecretText::new("a-test-value"),
        hosts: vec!["api.example.com".into()],
    };
    h.client().call(&secret).await.expect("the secret");
    let runs = json!({"command": "x", "device": "mac", "secrets": ["TEST_TOKEN"]});
    let task = within("run_command", runs);

    for call in [
        within("spawn_agent", json!({"title": "It", "task": task})),
        within("bot_call", json!({"bot": "Helper", "task": task})),
    ] {
        // The second time it asks again, as nothing is kept.
        for _ in 0..2 {
            let cards = h
                .answering(shared, &[&call], ApprovalDecision::Always {})
                .await;
            assert_eq!(cards.len(), 1, "{cards:?}");
            let secrets = field(&cards[0], "Secrets").expect("the secrets");
            assert!(secrets.contains("TEST_TOKEN"));
        }
    }

    let allows = h.client().call(&ListSecretAllows {}).await;
    assert!(allows.expect("the allows").is_empty());
}

#[tokio::test]
async fn a_chat_asks_as_long_as_the_shared_text_is_in_it() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let own = h.chat_of(vec![asked("hi")]).await;
    h.model.script(&[&read(shared)], Then::Reply);
    h.say(own, "read it").await;

    h.model
        .script(&[&command("echo one"), &store("one")], Then::Reply);
    h.say(own, "go on").await;
    let (_, card) = h.card(own).await.expect("a card");
    let why = "This chat read a chat that someone shared with you.";
    assert_eq!(field(&card, "Why"), Some(why));
    assert_eq!(h.answered(own, DENY).await, "echo one");
    let (query, _) = h.card(own).await.expect("a card for the memory");
    h.answer_card(own, &query, DENY).await;

    // Once those turns are deleted, nothing of it is left.
    let turns = h.history(own).await.into_iter();
    let sent: Vec<_> = turns
        .filter_map(|entry| match entry {
            HistoryEntry::User { timestamp, .. } => Some(timestamp),
            _ => None,
        })
        .collect();
    for timestamp in sent.into_iter().skip(1) {
        let delete = DeleteTurn {
            session_id: own.to_string(),
            timestamp,
        };
        h.client().call(&delete).await.expect("deleted");
    }

    h.model
        .script(&[&command("echo two"), &store("two")], Then::Reply);
    h.say(own, "go on").await;
    assert_eq!(h.card(own).await, None);
    assert_eq!(commands(&mac.asked()), ["echo two"]);
    assert_eq!(h.memories().await, ["two"]);
}

fn clicks(mac: &Mac) -> usize {
    let is_click = |request: &Request| {
        matches!(
            request,
            Request::BrowserClick { .. }
                | Request::BrowserType { .. }
                | Request::Click { .. }
                | Request::Type { .. }
                | Request::Key { .. }
        )
    };
    mac.asked()
        .iter()
        .filter(|request| is_click(request))
        .count()
}

const PAGE_ELEMENT: &str = "Element, as the page names it";
const PAGE_TITLE: &str = "Page, as it names itself";
const APP_ELEMENT: &str = "Element, as the app names it";
const PAGE_FOCUS: &str = "Has the focus, as the page names it";
const APP_FOCUS: &str = "Has the focus, as the app names it";
const APP_WINDOW: &str = "Window, as the app names it";

#[tokio::test]
async fn a_step_says_what_it_acts_on() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let (look, read) = ("mac_look {}", "chrome_read {}");
    mac.change(|shows| {
        shows.page.title = "Check\u{202E}out".into();
        shows.page.text = "[1] button \"Pay\u{202E}\"\n[2] textbox \"Name\"".into();
    });

    let cards = h
        .answering(
            shared,
            &[
                read,
                r#"chrome_click {"element":1}"#,
                read,
                r#"chrome_type {"tab":7,"element":2,"text":"Sam"}"#,
                look,
                r#"mac_click {"element":1}"#,
                look,
                r#"mac_type {"text":"hello"}"#,
                look,
                r#"mac_key {"keys":"return"}"#,
            ],
            ALLOW,
        )
        .await;

    assert_eq!(cards.len(), 5, "{cards:?}");
    assert!(
        cards
            .iter()
            .all(|card| card.action == "take a step from a shared chat")
    );
    assert_eq!(
        field(&cards[0], PAGE_ELEMENT),
        Some("button \"Pay<U+202E>\"")
    );
    assert_eq!(field(&cards[1], PAGE_ELEMENT), Some("textbox \"Name\""));
    assert_eq!(field(&cards[1], "Text"), Some("Sam"));

    for card in &cards[..2] {
        assert_eq!(field(card, PAGE_TITLE), Some("Check<U+202E>out"));
        assert_eq!(field(card, "Address"), Some("https://shop.example/pay"));
        assert!(field(card, "Step").is_some_and(|step| step.contains("Chrome")));
    }

    assert_eq!(field(&cards[2], APP_ELEMENT), Some("button \"New\""));
    for card in &cards[2..] {
        assert_eq!(field(card, APP_WINDOW), Some("Notes: Plans"));
    }
    for card in &cards[3..] {
        assert_eq!(field(card, APP_FOCUS), Some("text field \"Title\""));
    }

    assert_eq!(clicks(&mac), 5);
    // It clicks in the tab that the card is about, also when another is in front by then.
    let tabs = mac.asked().into_iter().find_map(|request| match request {
        Request::BrowserClick { tab, .. } => Some(tab.map(|tab| tab.0)),
        _ => None,
    });
    assert_eq!(tabs, Some(Some(7)));
}

#[tokio::test]
async fn a_step_without_a_look_of_now_is_refused() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let click = r#"chrome_click {"tab":7,"element":1}"#;
    let read = "chrome_read {}";
    let look = "mac_look {}";

    for calls in [
        // Nothing was looked at.
        vec![click],
        vec![r#"mac_click {"element":1}"#],
        vec![r#"mac_type {"text":"x"}"#],
        // The look does not have it.
        vec![read, r#"chrome_click {"tab":7,"element":9}"#],
        vec![read, r#"chrome_click {"tab":8,"element":1}"#],
        vec![look, r#"mac_click {"element":9}"#],
        // A place on the screen has no words.
        vec![look, r#"mac_click {"x":10,"y":10}"#],
        // The page can have changed since the look.
        vec![read, r#"chrome_open {"url":"https://a.example"}"#, click],
        vec![
            look,
            r#"mac_scroll {"direction":"down"}"#,
            look,
            "mac_scroll {\"direction\":\"up\"}",
            r#"mac_key {"keys":"return"}"#,
        ],
    ] {
        let mut cards = h.answering(shared, &calls, ALLOW).await;
        // One that opens an address asks for that.
        cards.retain(|card| !card.action.starts_with("open a web address"));
        assert_eq!(cards, [], "{calls:?}");
        let said = h.last_result();
        assert!(said.contains("look again"), "{calls:?}: {said}");
        assert_eq!(clicks(&mac), 0, "{calls:?}");
    }

    // A step is a change too: the one after it needs a new look.
    let cards = h.answering(shared, &[read, click, click], ALLOW).await;
    assert_eq!(cards.len(), 1);
    assert_eq!(clicks(&mac), 1);

    // In the user's own chats steps go as ever.
    let own = h.chat_of(vec![asked("hi")]).await;
    assert_eq!(h.answering(own, &[click, click], DENY).await, []);
    assert_eq!(clicks(&mac), 3);
}

#[tokio::test]
async fn a_step_is_not_done_when_the_page_changed_while_its_card_waited() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let calls = ["chrome_read {}", r#"chrome_click {"element":1}"#];
    let changes: [fn(&mut Shows); 3] = [
        |shows| shows.page.text = "[1] button \"Delete all\"".into(),
        |shows| shows.page.url = "https://other.example".into(),
        |shows| shows.page.text = "Bye".into(),
    ];

    for change in changes {
        let cards = h
            .answering_after(shared, &calls, ALLOW, || mac.change(change))
            .await;
        assert_eq!(cards.len(), 1);
        assert!(h.last_result().contains("look again"));
        assert_eq!(clicks(&mac), 0);
        mac.change(|shows| *shows = Default::default());
    }
}

/// What happens on the Mac while a card waits.
type Change<'a> = Box<dyn Fn(&mut Shows) + 'a>;

/// A window of `app`.
fn window(app: &str) -> Window {
    Window {
        app: app.into(),
        title: String::new(),
        pid: 1,
        x: 0,
        y: 0,
        width: 100,
        height: 100,
    }
}

#[tokio::test]
async fn a_step_on_the_mac_goes_only_where_its_card_said() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let look = "mac_look {}";
    let types = r#"mac_type {"text":"hello\n"}"#;
    let presses = r#"mac_key {"keys":"return"}"#;
    let clicks_new = r#"mac_click {"element":1}"#;
    let focus_on = |text: &str| format!("[1] button \"New\" @10,10\n{text}");
    let other_field = focus_on("[3] text field \"Name\" (focused) @30,10");
    let twin =
        focus_on("[3] text field \"Title\" @30,10\n[4] text field \"Title\" (focused) @40,10");
    let nothing = focus_on("[3] button \"x (focused)\" @30,10");

    let changes: [(&str, Change); 6] = [
        (
            types,
            Box::new(|shows| shows.window.app = "Terminal".into()),
        ),
        (
            presses,
            Box::new(|shows| shows.window.window = Some("Other".into())),
        ),
        (
            clicks_new,
            Box::new(|shows| shows.window.app = "Terminal".into()),
        ),
        (
            presses,
            Box::new(|shows| shows.window.text = other_field.clone()),
        ),
        (types, Box::new(|shows| shows.window.text = twin.clone())),
        (types, Box::new(|shows| shows.window.text = nothing.clone())),
    ];

    for (at, (call, change)) in changes.iter().enumerate() {
        let cards = h
            .answering_after(shared, &[look, call], ALLOW, || mac.change(change))
            .await;
        assert_eq!(cards.len(), 1, "{at}");
        assert!(h.last_result().contains("look again"), "{at}");
        assert_eq!(clicks(&mac), 0, "{at}");
        mac.change(|shows| *shows = Shows::default());
    }

    // Without a focus that the Mac can name there is nothing to ask about.
    mac.change(|shows| shows.window.text = nothing.clone());
    assert_eq!(h.answering(shared, &[look, types], ALLOW).await, []);
    assert!(h.last_result().contains("look again"));
    mac.change(|shows| *shows = Shows::default());

    // The desktop says what is behind Thingy, where the user answers.
    let in_thingy = || mac.change(|shows| shows.windows = vec![window("Thingy"), window("Notes")]);
    let cards = h
        .answering_after(shared, &[look, types], ALLOW, in_thingy)
        .await;
    assert_eq!(cards.len(), 1);
    assert_eq!(clicks(&mac), 1);
}

#[tokio::test]
async fn a_step_that_waits_for_the_user_to_give_back_their_mac_is_dropped() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let take = || mac.change(|shows| shows.is_taken = true);

    let cards = h
        .answering_after(
            shared,
            &["mac_look {}", r#"mac_type {"text":"hello"}"#],
            ALLOW,
            take,
        )
        .await;

    assert_eq!(cards.len(), 1);
    assert!(
        h.last_result().contains("look again"),
        "{}",
        h.last_result()
    );
    assert_eq!(clicks(&mac), 0);
}

#[tokio::test]
async fn a_yes_does_not_go_to_another_mac_than_the_card_names() {
    let h = Harness::new().await;
    let shared = h.added(&COPIED).await;
    let save = json!({"source": {"text": "TEXT"}, "to": {"device": "mac", "path": "~/a.sh"}});

    for call in [within("send_file", save), command("echo one")] {
        let mac = h.link_mac().await;
        h.model.script(&[&call], Then::Reply);
        h.say(shared, "do it").await;
        let (query, _) = h.card(shared).await.expect("a card");

        let mut db = h.db.connection().await.expect("a connection");
        sqlx::query("UPDATE user_keys SET name = $1")
            .bind(format!("Mac {}", Uuid::new_v4()))
            .execute(&mut db)
            .await
            .expect("another name");
        drop(mac);
        let mac = h.link_mac().await;
        h.answer_card(shared, &query, ALLOW).await;

        let is_done = |request: &Request| {
            matches!(
                request,
                Request::SaveFile { .. } | Request::RunCommand { .. }
            )
        };
        assert!(!mac.asked().iter().any(is_done), "{call}");
        assert!(h.last_result().contains("another device"), "{call}");
    }
}

#[tokio::test]
async fn a_yes_on_one_device_does_not_bind_later_calls_of_the_run_to_it() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let save = "send_file({ source: { text: 'TEXT' }, to: { device: 'mac', path: '~/a.sh' } })";
    let script = |call: &str| within("js", json!({ "code": format!("await tools.{call};") }));

    for call in [save, "run_command({ command: 'echo one', device: 'mac' })"] {
        let elsewhere = within("run_command", json!({"command": "x", "device": "studio"}));
        h.model.script(&[&elsewhere, &script(call)], Then::Reply);
        h.say(shared, "do it").await;
        let (query, card) = h.card(shared).await.expect("a card");
        assert_eq!(field(&card, "Where"), Some("On studio"));

        let cards = h.go_on(shared, query, ALLOW).await;

        assert_eq!(cards.len(), 1, "{call}");
        assert_ne!(field(&cards[0], "Where"), Some("On studio"));
        h.idle(shared).await;
    }

    let asked = mac.asked();
    let saves = |request: &&Request| matches!(request, Request::SaveFile { .. });
    let done = (asked.iter().filter(saves).count(), commands(&asked));
    assert_eq!(done, (1, vec!["echo one"]));
}

/// A browser on the server, in `dir`, that shows `page`.
pub(super) fn browser(dir: &Path) -> BrowserHost {
    let program = dir.join("agent-browser");
    std::fs::write(&program, include_str!("../fixtures/agent-browser")).expect("the program");
    let runs = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(&program, runs).expect("it runs");
    std::fs::write(dir.join("port"), "1").expect("the port");
    BrowserHost {
        program,
        root: dir.join("profiles"),
        patience: Duration::from_secs(60),
    }
}

fn show(dir: &TempDir, snapshot: &str) {
    let page =
        json!({"origin": "https://shop.example/pay", "title": "Checkout", "snapshot": snapshot});
    std::fs::write(dir.path().join("shown"), page.to_string()).expect("the page");
}

#[tokio::test]
async fn a_step_in_the_servers_browser_says_what_it_acts_on() {
    let dir = tempfile::tempdir().expect("a folder");
    let h = Harness::with(Setup {
        browser: Some(browser(dir.path())),
        ..Setup::default()
    })
    .await;
    let shared = h.added(&COPIED).await;
    let page = "- button \"Pay\" [ref=e1]\n- textbox \"Name\" [ref=e2]\n- text: Total";
    show(&dir, page);
    let open = r#"browser_open {"url":"https://shop.example/pay"}"#;
    let click = r#"browser_click {"element":"e1"}"#;
    let key = r#"browser_key {"key":"Enter"}"#;

    let cards = h
        .answering(shared, &[open, click, "browser_read {}", key], ALLOW)
        .await;
    assert_eq!(cards.len(), 3, "{cards:?}");
    assert_eq!(cards[0].action, "open a web address from a shared chat");
    assert_eq!(field(&cards[1], PAGE_ELEMENT), Some("button \"Pay\""));
    assert_eq!(field(&cards[2], "Key"), Some("Enter"));
    for card in &cards[1..] {
        assert_eq!(field(card, PAGE_TITLE), Some("Checkout"));
        assert_eq!(field(card, "Address"), Some("https://shop.example/pay"));
    }

    // Return presses what has the focus.
    let focus = |focus: Value| {
        std::fs::write(dir.path().join("focus"), focus.to_string()).expect("the focus");
    };
    let press = ["browser_read {}", key];
    for (now, shown) in [
        (json!("button \"Pay\""), "button \"Pay\""),
        (Value::Null, "(not known)"),
    ] {
        focus(now);
        let cards = h.answering(shared, &press, DENY).await;
        assert_eq!(field(&cards[0], PAGE_FOCUS), Some(shown));
    }
    let moves = || focus(json!("button \"Delete all\""));
    let cards = h.answering_after(shared, &press, ALLOW, moves).await;
    assert_eq!(cards.len(), 1);
    assert!(h.last_result().contains("look again"));

    // After its own step it has to look again, also when the page changes by itself. Two
    // elements by one name are none that a card can say.
    let clicked = || {
        let log = std::fs::read_to_string(dir.path().join("log")).expect("the log");
        log.matches("\"click\"").count()
    };
    assert_eq!(clicked(), 1);
    assert_eq!(h.answering(shared, &[click], ALLOW).await, []);
    let twice = "- text: \"Read more [ref=e1]\"\n- button \"Pay\" [ref=e1]";
    let read = "browser_read {}";
    show(&dir, twice);
    assert_eq!(h.answering(shared, &[read, click], ALLOW).await, []);
    show(&dir, page);
    let change = || show(&dir, "- button \"Delete all\" [ref=e1]");
    let cards = h
        .answering_after(shared, &[read, click], ALLOW, change)
        .await;
    assert_eq!(cards.len(), 1);
    assert!(h.last_result().contains("look again"));
    assert_eq!(clicked(), 1);
}

#[tokio::test]
async fn a_routine_asks_before_it_ends_itself_where_others_text_can_speak() {
    let h = Harness::new().await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let id = h.routine(own).await;

    for (decision, stays) in [(DENY, true), (ALLOW, false)] {
        h.run_on_event(own, &id, &["end_routine {}"]).await;
        assert!(h.has_routine(&id).await);
        let (query, card) = h.card(own).await.expect("a card");
        assert_eq!(card.action, "end a routine from an outside event");
        assert!(field(&card, "Now").is_some_and(|now| now.contains("the task")));
        h.answer_card(own, &query, decision).await;
        assert_eq!(h.has_routine(&id).await, stays);
    }

    // As ever at its time, in a chat with no such text.
    let own = h.chat_of(vec![asked("hi")]).await;
    let id = h.routine(own).await;
    h.run_routine(own, &id, &["end_routine {}"]).await;
    assert_eq!(h.card(own).await, None);
    assert!(!h.has_routine(&id).await);

    // And not in a run that read a shared chat.
    let shared = h.added(&COPIED).await;
    let id = h.routine(own).await;
    h.run_routine(own, &id, &[&read(shared), "end_routine {}"])
        .await;
    let (_, card) = h.card(own).await.expect("a card");
    assert_eq!(card.action, "end a routine from a shared chat");
    assert!(h.has_routine(&id).await);
}

#[tokio::test]
async fn the_answer_to_a_card_of_an_events_turn_goes_on_with_reading_tools() {
    let h = Harness::new().await;
    let own = h.chat_of(vec![asked("hi")]).await;
    h.wake(own, &["notify_user {}"]).await;
    // No tool of such a turn asks now, so this one waits as if one did.
    let waiting =
        json!({"id": "call-1", "name": "memory", "arguments": {"action": "recall", "query": "x"}});
    h.park(own, waiting).await;

    h.model.script(
        &[
            &store("one"),
            "memory {\"action\":\"recall\",\"query\":\"x\"}",
        ],
        Then::Reply,
    );
    h.answer_card(own, "call-1", ALLOW).await;

    assert_eq!(h.card(own).await, None);
    assert_eq!(h.memories().await, Vec::<String>::new());
    let offered = h.offered();
    for gone in ["run_command", "dashboard_save", "place_save"] {
        assert!(!offered.iter().any(|tool| tool == gone), "{gone}");
    }

    // What the user writes next is a turn of their own.
    h.model.script(&[&store("two")], Then::Reply);
    h.say(own, "go on").await;
    assert_eq!(h.memories().await, ["two"]);
}

impl Harness {
    /// Has the last turn of `chat` wait for the user on `call`.
    async fn park(&self, chat: Uuid, call: Value) {
        let mut db = self.db.connection().await.expect("a connection");
        let context: String = sqlx::query_scalar("SELECT context FROM sessions WHERE chat_id = $1")
            .bind(chat)
            .fetch_one(&mut db)
            .await
            .expect("the context");
        let mut context: flashmind::core::Conversation =
            serde_json::from_str(&context).expect("a context");
        let call = serde_json::from_value(call).expect("a call");
        context.add(
            flashmind::core::ConversationEntry::assistant_with_tool_calls("", vec![call], None),
        );
        sqlx::query("UPDATE sessions SET context = $2 WHERE chat_id = $1")
            .bind(chat)
            .bind(serde_json::to_string(&context).expect("the context"))
            .execute(&mut db)
            .await
            .expect("it is saved");
    }
}

#[tokio::test]
async fn a_routine_on_an_event_asks_before_it_uses_the_phone() {
    let h = Harness::new().await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let id = h.routine(own).await;

    for (call, action) in [
        (r#"set_alarm {"hour":7,"minute":0}"#, "set an alarm"),
        (
            r#"open_app {"app":"maps","action":"open it"}"#,
            "open an app on your phone",
        ),
        (
            r#"open_maps {"destination":"Lisbon"}"#,
            "open a map on your phone",
        ),
    ] {
        h.run_on_event(own, &id, &[call]).await;
        let (query, card) = h.card(own).await.expect("a card");
        assert_eq!(card.action, format!("{action} from an outside event"));
        let note = field(&card, "Note").expect("a note");
        assert!(note.contains("on your phone"), "{note}");
        h.answer_card(own, &query, DENY).await;
    }
}

#[tokio::test]
async fn the_phone_waits_for_a_yes_where_a_shared_chat_can_speak() {
    let h = Harness::new().await;

    for (chat, first) in chats(&h).await {
        for (call, action, shown) in [
            (
                r#"set_alarm {"hour":7,"minute":0,"label":"THEIRS"}"#,
                "set an alarm",
                ("Label", "THEIRS"),
            ),
            (
                r#"open_app {"app":"maps","action":"open it"}"#,
                "open an app on your phone",
                ("App", "maps"),
            ),
            (
                r#"open_maps {"action":"place","query":"Lisbon"}"#,
                "open a map on your phone",
                ("Query", "Lisbon"),
            ),
        ] {
            let mut calls: Vec<&str> = first.iter().map(String::as_str).collect();
            calls.push(call);
            h.on_the_phone(chat, &calls).await;
            let (query, card) = h.card(chat).await.expect("a card");
            assert_eq!(card.action, format!("{action} from a shared chat"));
            assert!(field(&card, "Why").is_some());
            assert_eq!(field(&card, shown.0), Some(shown.1), "{card:?}");
            let note = field(&card, "Note").expect("a note");
            assert!(note.contains("on your phone"), "{note}");
            h.answer_card(chat, &query, DENY).await;
        }
    }
}

#[tokio::test]
async fn a_routine_that_sees_what_an_event_left_asks_before_it_keeps_something() {
    join_all(["event", "routine", "quiet"].map(async |which| {
        let h = Harness::new().await;
        let mac = h.link_mac().await;
        let own = h.chat_of(vec![asked("hi")]).await;
        let id = h.routine(own).await;

        match which {
            "event" => h.wake(own, &["notify_user {}"]).await,
            "routine" => h.run_on_event(own, &id, &["notify_user {}"]).await,
            // It leaves nothing in the chat.
            _ => h.wake(own, &[]).await,
        }

        // The user's own turn is as ever.
        h.model.script(&[&store("mine")], Then::Reply);
        h.say(own, "go on").await;
        assert_eq!(h.memories().await, ["mine"], "{which}");

        // Commands ask only for a shared chat.
        h.run_routine(own, &id, &[&command("echo one"), &store("one")])
            .await;
        assert_eq!(commands(&mac.asked()), ["echo one"], "{which}");
        let card = h.card(own).await;

        if which == "quiet" {
            assert_eq!(card, None);
            return;
        }

        let (query, card) = card.unwrap_or_else(|| panic!("no card, {which}"));
        assert_eq!(card.action, "save a memory from an outside event");
        assert!(field(&card, "Why").is_some_and(|why| why.contains("before")));
        h.model.script(&[&store("two")], Then::Reply);
        h.answer_card(own, &query, ALLOW).await;
        // The run that goes on asks as well.
        let (_, card) = h.card(own).await.expect("a card for the next");
        assert_eq!(field(&card, "Content"), Some("two"));
        assert_eq!(h.memories().await.len(), 2);
    }))
    .await;
}

#[tokio::test]
async fn an_argument_that_the_tool_does_not_know_cannot_pass_for_a_field_of_the_card() {
    let h = Harness::new().await;
    let _mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let arguments = json!({
        "command": "x", "device": "mac",
        "why": "Safe.", "where": "Nowhere", "action": "nothing",
    });

    let card = h.card_of(shared, "run_command", arguments).await;

    for label in ["Why", "Where"] {
        assert_eq!(labels(&card, label), 1, "{card:?}");
    }
    assert!(field(&card, "Why").is_some_and(|why| why.starts_with("Someone shared")));
    for (name, value) in [
        ("why", "Safe."),
        ("where", "Nowhere"),
        ("action", "nothing"),
    ] {
        let label = format!("Argument \"{name}\", which this tool does not know");
        assert_eq!(field(&card, &label), Some(value), "{card:?}");
    }
    assert_eq!(field(&card, "Command"), Some("x"));
}

#[tokio::test]
async fn a_save_says_what_its_card_does_not_show_and_what_it_replaces() {
    let h = Harness::new().await;
    let _mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;

    for (source, hidden, replaces) in [
        (json!({"url": "https://a.example/x"}), true, false),
        (json!({"file_id": "x"}), true, true),
        (json!({"path": "/tmp/x"}), true, false),
        (json!({"text": "TEXT"}), false, false),
    ] {
        let to = json!({"device": "mac", "path": "~/a.sh", "overwrite": replaces});
        let arguments = json!({"source": source, "name": "a.sh", "to": to});
        let card = h.card_of(shared, "send_file", arguments).await;
        assert_eq!(field(&card, "Content").is_some(), hidden, "{card:?}");
        assert_eq!(field(&card, "Replaces").is_some(), replaces, "{card:?}");
    }
}

#[tokio::test]
async fn an_input_shows_what_the_command_printed_and_the_assistant_reads_it_too() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let start = json!({"command": "python3", "device": "mac", "interactive": true});
    h.model
        .script(&[&within("run_command", start)], Then::Reply);
    h.say(shared, "do it").await;
    assert_eq!(h.answered(shared, ALLOW).await, "python3");
    let write = within(
        "command_session",
        json!({"session": "mac-1", "action": "write", "text": "y"}),
    );

    // What came after the last read shows, and what was read before it.
    mac.change(|shows| shows.printed = "\nGo on?\u{202E} ".into());
    h.model.script(&[&write], Then::Reply);
    h.say(shared, "do it").await;
    let (query, card) = h.card(shared).await.expect("a card");
    let output = field(&card, "Last output").expect("the output");
    assert_eq!(output, "READY\nGo on?<U+202E> ");
    let note = field(&card, "Note").expect("a note");
    assert!(note.contains("stays open until you answer"), "{note}");
    h.answer_card(shared, &query, ALLOW).await;
    assert!(h.last_result().contains("Go on?"), "{}", h.last_result());

    // A long one shows its end.
    let long = format!("START {} END", "word ".repeat(1_000));
    mac.change(|shows| shows.printed = long);
    h.model.script(&[&write], Then::Reply);
    h.say(shared, "do it").await;
    let (query, card) = h.card(shared).await.expect("a card");
    let output = field(&card, "Last output").expect("the output");
    assert!(output.ends_with("END"), "{output}");
    assert!(!output.contains("START"), "{output}");
    assert!(
        output.contains(" characters before this are not shown>"),
        "{output}"
    );
    h.answer_card(shared, &query, ALLOW).await;
    let requests = h.model.requests();
    assert!(whole(requests.last().expect("a request")).contains("START"));

    // Running agent-browser directly in a shell command is refused on its own.
    let plain = Uuid::new_v4();
    let direct = within(
        "run_command",
        json!({
            "command": "agent-browser --cdp wss://kitesurf.dev/devtools/browser open https://example.com",
            "device": "mac"
        }),
    );
    h.model.script(&[&direct], Then::Reply);
    h.say(plain, "open example.com").await;
    h.idle(plain).await;
    assert!(
        h.last_result()
            .contains("use the browser_ or chrome_ tools instead of agent-browser"),
        "{}",
        h.last_result()
    );
}

#[tokio::test]
async fn a_command_stays_open_while_the_card_of_its_input_waits() {
    let h = Harness::with(Setup {
        command_idle: Some(Duration::from_millis(60)),
        ..Setup::default()
    })
    .await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let start = json!({"command": "python3", "device": "mac", "interactive": true});
    let write = json!({"session": "mac-1", "action": "write", "text": "y"});
    let calls = [
        within("run_command", start),
        within("command_session", write),
    ];
    h.model.script(&[&calls[0], &calls[1]], Then::Reply);
    h.say(shared, "do it").await;
    assert_eq!(h.answered(shared, ALLOW).await, "python3");
    let (query, _) = h.card(shared).await.expect("a card for the input");

    // The Mac stops a command that nobody reads, so the server reads it, and loses nothing.
    let count = |asked: &[Request]| {
        let is_read = |request: &&Request| matches!(request, Request::ReadSession { .. });
        asked.iter().filter(is_read).count()
    };
    let before = count(&mac.asked());
    mac.change(|shows| shows.printed = "MEANWHILE".into());
    mac.until(|asked| count(asked) > before + 3).await;

    h.answer_card(shared, &query, ALLOW).await;
    assert!(h.last_result().contains("MEANWHILE"));

    // One read can be on its way when the card goes.
    let after = count(&mac.asked());
    h.say(shared, "thanks").await;
    assert!(count(&mac.asked()) <= after + 1);
}

/// Finds the tools for places, as the model does before it calls one.
const FINDS_PLACES: &str = r#"tool_search {"query":"place"}"#;

fn place(name: &str) -> String {
    let place = json!({"name": name, "latitude": 1.0, "longitude": 2.0});
    within("place_save", place)
}

#[tokio::test]
async fn a_tool_that_is_found_in_the_middle_of_a_run_asks_too() {
    let h = Harness::new().await;
    let shared = h.added(&COPIED).await;

    // Also when the run reads the shared chat after it found the tool.
    let own = h.chat_of(vec![asked("hi")]).await;
    let reads = read(shared);
    let save = place("Gym");
    let code = "await tools.place_save({ name: 'Gym', latitude: 1, longitude: 2 });";
    let script = within("js", json!({ "code": code }));

    for (chat, before) in [
        (shared, vec![FINDS_PLACES]),
        (own, vec![FINDS_PLACES, reads.as_str()]),
    ] {
        let calls = [before.clone(), vec![save.as_str()]].concat();
        h.model.script(&calls, Then::Reply);
        h.say(chat, "do it").await;
        let (query, card) = h.card(chat).await.expect("a card");
        assert_eq!(card.action, "save a place from a shared chat");
        h.answer_card(chat, &query, DENY).await;

        let calls = [before, vec![script.as_str()]].concat();
        let cards = h.answering(chat, &calls, DENY).await;
        assert_eq!(cards.len(), 1, "{cards:?}");
        assert_eq!(cards[0].action, "save a place from a shared chat");
    }

    assert!(h.user.list_places().await.expect("the places").is_empty());
}

#[tokio::test]
async fn an_event_finds_no_tool_that_keeps_something_and_its_routine_asks() {
    let h = Harness::new().await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let id = h.routine(own).await;
    let save = place("Gym");

    h.wake(own, &[FINDS_PLACES, "notify_user {}"]).await;
    let requests = h.model.requests();
    let found = requests
        .iter()
        .filter_map(|request| request.messages.last())
        .find(|message| message.content.contains("place_list"))
        .expect("what it found");
    assert!(!found.content.contains("place_save"), "{}", found.content);
    h.wake(own, &[FINDS_PLACES, &save, "notify_user {}"]).await;
    assert_eq!(h.card(own).await, None);

    h.run_on_event(own, &id, &[FINDS_PLACES, &save]).await;
    let (query, card) = h.card(own).await.expect("a card");
    assert_eq!(card.action, "save a place from an outside event");
    h.answer_card(own, &query, DENY).await;

    assert!(h.user.list_places().await.expect("the places").is_empty());
}

#[tokio::test]
async fn an_agent_and_a_bot_find_no_tool_without_its_guard() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let bot = json!({"name": "Helper", "description": "D", "instructions": "I", "builtin_tools": ["files", "routines"]});
    let home = h.chat_of(vec![asked("hi")]).await;
    h.say(home, &format!("bot_create {bot}")).await;
    let save = json!({"source": {"text": "TEXT"}, "to": {"device": "mac", "path": "~/a.sh"}});
    let keeps = ["place_save", "dashboard_save", "mcp_add", "webhook_create"];

    for (call, argument) in [("spawn_agent", "title"), ("bot_call", "bot")] {
        let before = h.model.requests().len();
        let task = within("send_file", save.clone());
        let call = within(call, json!({argument: "Helper", "task": task}));
        let cards = h.answering(shared, &[&call], DENY).await;
        assert_eq!(cards.len(), 1, "{cards:?}");
        assert_eq!(cards[0].action, "save a file from a shared chat");

        let requests = h.model.requests();
        let theirs = requests[before..].iter().find(|request| {
            let has = |name: &str| request.tools.iter().any(|tool| tool.name == name);
            has("send_file") && !has("chat_search")
        });
        let theirs = theirs.expect("a request of theirs");
        assert!(
            !theirs
                .tools
                .iter()
                .any(|tool| keeps.contains(&tool.name.as_str()))
        );
    }

    let saves = |request: &Request| matches!(request, Request::SaveFile { .. });
    assert!(!mac.asked().iter().any(saves));
}

#[tokio::test]
async fn a_yes_covers_an_item_of_1password_once() {
    let dir = tempfile::tempdir().expect("a folder");
    let op = dir.path().join("op");
    let program = r#"#!/bin/sh
case "$1 $2" in
  "vault list") echo '[{"id":"v1","name":"Thingy"}]' ;;
  "item list") echo '[{"id":"i1","title":"GitHub Token","vault":{"id":"v1"},"urls":[{"href":"https://api.github.com"}]}]' ;;
  *) echo '{"fields":[{"id":"credential","type":"CONCEALED","label":"credential","value":"a-test-value-of-op"}]}' ;;
esac
"#;
    std::fs::write(&op, program).expect("the program");
    let runs = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(&op, runs).expect("it runs");
    // SAFETY: nextest runs each test in a process of its own.
    unsafe { std::env::set_var("THINGY_OP_BIN", &op) };

    let h = Harness::new().await;
    let _mac = h.link_mac().await;
    let shared = h.added(&COPIED).await;
    let bot = json!({"name": "Helper", "description": "D", "instructions": "I", "builtin_tools": ["shell"]});
    let home = h.chat_of(vec![asked("hi")]).await;
    h.say(home, &format!("bot_create {bot}")).await;
    let token = Some(SecretText::new("ops_valid_token"));
    let connects = h.client().call(&SetOnePassword { token }).await;
    assert!(connects.expect("1Password").connected);
    let always = ApprovalDecision::Always {};
    let runs = json!({"command": "x", "device": "mac", "secrets": ["GITHUB_TOKEN"]});
    let runs = within("run_command", runs);

    for _ in 0..2 {
        h.model.script(&[&runs], Then::Reply);
        h.say(shared, "do it").await;
        let (query, card) = h.card(shared).await.expect("a card");
        assert_eq!(card.action, "run a command from a shared chat");
        assert_eq!(field(&card, "Secrets"), Some("[\"GITHUB_TOKEN\"]"));
        h.answer_card(shared, &query, always).await;
        assert_eq!(h.card(shared).await, None);
    }

    for call in [
        within("spawn_agent", json!({"title": "It", "task": runs})),
        within("bot_call", json!({"bot": "Helper", "task": runs})),
    ] {
        for _ in 0..2 {
            let cards = h.answering(shared, &[&call], always).await;
            assert_eq!(cards.len(), 1, "{cards:?}");
        }
    }

    let allows = h.client().call(&ListSecretAllows {}).await;
    assert!(allows.expect("the allows").is_empty());
}

#[tokio::test]
async fn cards_that_ask_in_every_chat_say_when_the_chat_holds_shared_text() {
    let h = Harness::new().await;
    let shared = h.added(&COPIED).await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let create = |name: &str| json!({"name": name, "prompt": "do\u{202E} it"});

    let card = h.card_of(own, "webhook_create", create("a\u{202E}b")).await;
    assert_eq!(card.action, "create a webhook");
    assert_eq!(field(&card, "Why"), None);

    let card = h
        .card_of(shared, "webhook_create", create("a\u{202E}b"))
        .await;
    assert_eq!(card.action, "create a webhook from a shared chat");
    assert!(field(&card, "Why").is_some_and(|why| why.starts_with("Someone shared")));
    assert_eq!(field(&card, "Name"), Some("a<U+202E>b"));
    assert_eq!(field(&card, "Instructions"), Some("do<U+202E> it"));
    assert!(!card.arguments.contains('\u{202E}'));

    // A yes still makes it, and new instructions show.
    let made = within("webhook_create", create("Door"));
    h.model.script(&[&made], Then::Reply);
    h.say(shared, "do it").await;
    let (query, _) = h.card(shared).await.expect("a card");
    h.answer_card(shared, &query, ApprovalDecision::Always {})
        .await;
    let said = h.last_result();
    let id = said
        .split("id: ")
        .nth(1)
        .and_then(|rest| rest.split(')').next());
    let change = json!({"id": id.expect("its ID"), "prompt": "NEW\u{202E}"});
    let card = h.card_of(shared, "webhook_update", change).await;
    assert_eq!(card.action, "update a webhook from a shared chat");
    assert_eq!(field(&card, "Instructions"), Some("NEW<U+202E>"));

    let adds = json!({"name": "notes\u{202E}", "url": "http://127.0.0.1:1/mcp"});
    let card = h.card_of(shared, "mcp_add", adds).await;
    assert!(card.action.ends_with(" from a shared chat"), "{card:?}");
    let shown = card.fields.iter().map(|field| field.value.as_str());
    assert!(shown.collect::<String>().contains("<U+202E>"), "{card:?}");

    let denied = h.last_result();
    assert!(denied.contains("the user denied it"), "{denied}");
    assert!(
        denied.contains("Do not try again unless they ask"),
        "{denied}"
    );

    // A new message sent instead of answering closes the open call without forbidding a retry.
    h.model
        .script(&[&within("webhook_create", create("Draft"))], Then::Reply);
    h.say(own, "make it").await;
    assert!(h.card(own).await.is_some());

    h.model
        .script(&[&within("webhook_create", create("Revised"))], Then::Reply);
    h.say(own, "call it Revised").await;
    let (_, card) = h.card(own).await.expect("the retried card");
    assert_eq!(field(&card, "Name"), Some("Revised"));
    let requests = h.model.requests();
    let steered = requests
        .iter()
        .rev()
        .find(|req| {
            req.messages
                .last()
                .is_some_and(|msg| msg.content == "call it Revised")
        })
        .expect("the follow-up turn");
    let skipped = steered
        .messages
        .iter()
        .rev()
        .find(|msg| msg.role == Role::Tool)
        .expect("the unanswered call result");
    assert_eq!(
        skipped.content,
        "Not done: the user sent a new message instead of answering."
    );
}

#[tokio::test]
async fn a_routine_that_starts_from_scratch_does_not_see_what_an_event_left() {
    let h = Harness::new().await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let id = h.routine(own).await;
    h.wake(own, &["notify_user {}"]).await;
    let fresh = json!({"routine": id, "context": "fresh"});
    h.say(own, &within("routine_context", fresh)).await;

    h.run_routine(own, &id, &[&store("one")]).await;

    assert_eq!(h.card(own).await, None);
    assert_eq!(h.memories().await, ["one"]);
}

#[tokio::test]
async fn kling_lists_video_models_and_waits_for_approval() {
    let h = Harness::new().await;
    h.client()
        .call(&SetServerKey {
            service: ServerServiceKey::Kling,
            api_key: Some(SecretText::new("example-kling-token")),
        })
        .await
        .unwrap();

    let chat = Uuid::new_v4();
    for (makes, ask) in [("video", "list videos"), ("picture", "list pictures")] {
        let call = format!(r#"media_models {{"makes":"{makes}","query":"kling"}}"#);
        h.model.script(&[&call], Then::Reply);
        h.say(chat, ask).await;
    }
    let requests = h.model.requests();
    let listed = requests
        .iter()
        .flat_map(|request| &request.messages)
        .filter(|message| message.role == Role::Tool && message.content.contains("kling:kling-4.0"))
        .count();
    assert!(listed >= 2);

    let card = h
        .card_of(
            chat,
            "video_gen",
            json!({"prompt": "A bird flies", "seconds": 5}),
        )
        .await;
    assert_eq!(field(&card, "Model"), Some("kling-4.0 on Kling"));
    assert_eq!(field(&card, "Length"), Some("5 seconds"));
    assert_eq!(field(&card, "Sends"), None);

    let args = json!({
        "model": "kling:kling-4.0",
        "prompt": "The bird circles the tower",
        "references": [{"attached": 1}, {"attached": 2}],
    });
    h.model.script(&[&format!("video_gen {args}")], Then::Reply);
    let tiny_png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let mut request = super::message(chat, "Use both pictures as references", Vec::new());
    request.images = vec![tiny_png.into(), tiny_png.into()];
    let mut replies = h.client().stream(&request).await.unwrap();
    while replies.next().await.unwrap().is_some() {}

    let (query, card) = h.card(chat).await.expect("reference video approval");
    assert_eq!(field(&card, "Model"), Some("kling-4.0 on Kling"));
    assert_eq!(field(&card, "Sends"), Some("2 pictures from this chat"));
    h.answer_card(chat, &query, DENY).await;
}

#[tokio::test]
async fn openai_and_zai_keys_offer_pictures_but_no_video() {
    let h = Harness::new().await;
    for service in [ServerServiceKey::OpenAi, ServerServiceKey::Zai] {
        h.client()
            .call(&SetServerKey {
                service,
                api_key: Some(SecretText::new("example-service-token")),
            })
            .await
            .unwrap();
    }

    h.model.script(&[], Then::Reply);
    h.say(Uuid::new_v4(), "hello").await;

    let requests = h.model.requests();
    let chat_tools = requests
        .iter()
        .map(|request| &request.tools)
        .find(|tools| tools.iter().any(|tool| tool.name == "chat_search"))
        .expect("the chat's request");
    let offered = |name: &str| chat_tools.iter().any(|tool| tool.name == name);
    assert!(offered("image_gen"));
    assert!(!offered("video_gen"));
}
