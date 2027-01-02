//! What the assistant may do in a run that another person's text can speak
//! through: commands and steps on a device wait for the user's OK there, and
//! nowhere else. A run that an outside event started keeps nothing by itself.

use super::{
    Harness, Then,
    added::{COPIED, whole},
    asked,
    asks::{field, read},
    message,
};
use serde_json::json;
use thingy_server::protocol::{
    AddSecret, AnswerApproval, Approval, ApprovalDecision, DeviceQuery, Event as StreamEvent,
    ListSecretAllows, RunEvent, SecretText, WatchCommands, client::Replies, desktop::Request,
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
                openui: false,
            };
            client.call(&answer).await.expect("answered");
        }

        cards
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
async fn a_chat_says_a_command_still_runs_until_it_ends() {
    let h = Harness::new().await;
    let mac = h.link_mac().await;
    let chat = h.chat_of(vec![asked("hi")]).await;
    h.model.script(&[&command("render")], Then::Reply);
    h.say(chat, "do it").await;
    h.idle(chat).await;

    let watch = WatchCommands { session_id: chat };
    let mut running = h.client().stream(&watch).await.expect("it watches");
    let now = running.next().await.expect("it reads").expect("a list");
    assert_eq!(now.commands, ["render"]);

    mac.change(|shows| shows.ended.notify_one());
    let after = running.next().await.expect("it reads").expect("a list");
    assert!(after.commands.is_empty(), "{after:?}");
}
