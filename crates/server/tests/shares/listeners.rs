//! Event listeners where another person's text can speak: setting one up keeps a
//! connection open to an address for good, so each call shows a card with all it does. What a
//! listener hears is outside text, also in a shared chat.

use super::{
    Harness, Then,
    asks::{field, store},
    cards::{ALLOW, DENY, within},
    commands::chats,
};
use chrono::Utc;
use serde_json::{Value, json};
use std::time::Duration;
use thingy_server::{
    protocol::{Approval, ApprovalDecision},
    routines::events::{self, AppEvent, DedupeKey, EventApp, EventKind, Source},
};
use uuid::Uuid;

const URL: &str = "wss://stream.example.com/live?told=SECRET%20PLAN";

/// A stream whose address and first message say something to its host.
fn source() -> Value {
    json!({"websocket": {"url": URL, "send": ["hel\u{202E}lo"]}})
}

impl Harness {
    /// Has the model call `tool` in `chat` after `first`, and answers its card with `decision`.
    async fn decided(
        &self,
        chat: Uuid,
        first: &[String],
        (tool, arguments): (&str, &Value),
        decision: ApprovalDecision,
    ) -> Approval {
        let call = within(tool, arguments.clone());
        let mut calls: Vec<&str> = first.iter().map(String::as_str).collect();
        calls.push(&call);
        self.model.script(&calls, Then::Reply);
        self.say(chat, "do it").await;
        let (query, card) = self.card(chat).await.expect("a card");
        self.answer_card(chat, &query, decision).await;
        assert_eq!(self.card(chat).await, None, "one card for one call");
        card
    }

    /// The routine that replies in `chat`.
    async fn routine_in(&self, chat: Uuid) -> String {
        let routines = self.user.list_crons().await.expect("the routines");
        let mut routines = routines.into_iter();
        let made = routines.find(|routine| routine.chat_id == Some(chat.to_string()));
        made.expect("a routine that replies there").id
    }

    /// Something that a listener for `routine` heard.
    async fn hears(&self, routine: &str) {
        let event = AppEvent {
            app: EventApp::Listener,
            kind: EventKind::Listener,
            key: DedupeKey::new(&["listener", &Uuid::new_v4().to_string()]),
            summary: "Door: it opened".into(),
            detail: None,
            ids: json!({"listener_id": Uuid::new_v4(), "routine_id": routine}),
            raw: json!({}),
            source: Source::Listener,
            occurred: Utc::now(),
        };
        events::accept(&self.app, &self.user, event)
            .await
            .expect("the event is stored");
    }
}

#[tokio::test]
async fn setting_up_a_listener_asks_with_all_that_it_does() {
    let h = Harness::new().await;
    let routine = json!({"topic": "listeners", "label": "Door", "task": "Tell me"});

    for (chat, first) in chats(&h).await {
        let card = h
            .decided(chat, &first, ("event_routine", &routine), ALLOW)
            .await;
        assert_eq!(card.action, "add a routine from a shared chat");
        let made = h.routine_in(chat).await;

        let create = json!({
            "name": "Do\u{202E}or",
            "routine": made,
            "source": source(),
            "rules": {"include": ["/door"]},
        });

        // Always is for the one call.
        for decision in [ApprovalDecision::Always {}, DENY] {
            let card = h
                .decided(chat, &[], ("listener_create", &create), decision)
                .await;
            assert_eq!(card.action, "create a listener from a shared chat");
            assert!(field(&card, "Why").is_some());
            assert_eq!(field(&card, "Name"), Some("Do<U+202E>or"));
            assert_eq!(field(&card, "Address"), Some(URL));
            assert_eq!(field(&card, "Sends"), Some("hel<U+202E>lo"));
            assert!(field(&card, "Rules").is_some_and(|rules| rules.contains("/door")));
        }

        let listeners = h.user.listeners().await.expect("the listeners");
        let [listener] = listeners.as_slice() else {
            panic!("one yes makes one listener: {listeners:?}");
        };
        let on = json!({"id": listener.id, "enabled": true});
        let card = h.decided(chat, &[], ("listener_update", &on), DENY).await;
        assert_eq!(card.action, "change a listener from a shared chat");
        let now = field(&card, "Now").expect("what it is now");
        assert!(now.contains(URL) && now.contains("turned off"), "{now}");

        let preview = json!({"source": source()});
        let card = h
            .decided(chat, &[], ("listener_preview", &preview), DENY)
            .await;
        assert_eq!(card.action, "listen to a stream from a shared chat");
        assert_eq!(field(&card, "Address"), Some(URL));

        // A script's calls ask one by one.
        let code = format!("for (const _ of [1, 2]) await tools.listener_preview({preview});");
        let script = within("js", json!({ "code": code }));
        let cards = h
            .answering(chat, &[&script], ApprovalDecision::Always {})
            .await;
        assert_eq!(cards.len(), 2, "{cards:?}");
        assert!(cards.iter().all(|card| field(card, "Address") == Some(URL)));

        let gone = json!({"id": listener.id});
        let card = h
            .decided(chat, &[], ("listener_delete", &gone), ALLOW)
            .await;
        assert_eq!(card.action, "delete a listener from a shared chat");
        assert!(field(&card, "Now").is_some());
        assert!(h.user.listeners().await.expect("none").is_empty());
    }
}

#[tokio::test]
async fn the_listener_cards_of_the_users_own_chats_are_as_ever() {
    let h = Harness::new().await;
    let own = h.chat_of(vec![super::asked("hi")]).await;

    let preview = json!({"source": source()});
    let card = h.card_of(own, "listener_preview", preview).await;

    assert_eq!(card.action, "listen to a stream");
    let labels: Vec<_> = card.fields.iter().map(|field| &*field.label).collect();
    assert_eq!(labels, ["Connects to", "Sends", "Reads"]);
}

#[tokio::test]
async fn what_a_listener_hears_keeps_nothing_by_itself_in_the_chat_it_replies_in() {
    let h = Harness::new().await;
    events::start(
        &h.app,
        events::Settings {
            listener_window: Duration::ZERO,
            tick: Duration::from_millis(20),
            poll: false,
            ..events::Settings::default()
        },
    );
    let shared = h.added(&super::added::COPIED).await;
    let own = h.chat_of(vec![super::asked("hi")]).await;

    let routine = json!({"topic": "listeners", "label": "Door", "task": "Tell me"});

    for (chat, from) in [
        (own, " from an outside event"),
        (shared, " from a shared chat"),
    ] {
        h.say(chat, &within("event_routine", routine.clone())).await;

        if let Some((query, _)) = h.card(chat).await {
            h.answer_card(chat, &query, ALLOW).await;
        }

        let id = h.routine_in(chat).await;
        h.model.script(&[&store("HEARD")], Then::Reply);
        h.hears(&id).await;
        let (query, card) = h.until(async || h.card(chat).await).await;
        assert_eq!(card.action, format!("save a memory{from}"));
        h.answer_card(chat, &query, DENY).await;

        // A routine at its time can repeat what the listener heard.
        let cron = json!({"schedule": "0 9 * * *", "task": "the task"});
        h.say(chat, &within("cron_create", cron)).await;

        if let Some((query, _)) = h.card(chat).await {
            h.answer_card(chat, &query, ALLOW).await;
        }

        let timed = h.user.list_crons().await.expect("the routines").remove(0);
        h.run_routine(chat, &timed.id, &[&store("LATER")]).await;
        let (query, card) = h.until(async || h.card(chat).await).await;
        assert_eq!(card.action, format!("save a memory{from}"));
        h.answer_card(chat, &query, DENY).await;
    }

    assert!(h.memories().await.is_empty());
}
