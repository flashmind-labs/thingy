//! What the card of a call says where another person's text can speak through a
//! run, and what a yes to it covers: that call, once.

use super::{
    Harness, Then,
    added::COPIED,
    asks::{Mac, Shows, field},
    commands::{chats, command, commands},
};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use thingy_server::protocol::{ApprovalDecision, desktop::Request};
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
