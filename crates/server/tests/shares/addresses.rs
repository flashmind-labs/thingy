//! Web addresses that the assistant opens in a run that another person's text can
//! speak through: each waits for the user's OK, as the address can carry what the
//! assistant knows.

use super::{
    Harness, Then, asked,
    asks::field,
    cards::{ALLOW, DENY, within},
    commands::chats,
};
use axum::{
    Json, Router,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use thingy_server::protocol::{Approval, ApprovalDecision, PermissionLevel, SetAppPermissions};
use tokio::net::TcpListener;

const OPENS: &str = "open a web address from a shared chat";

/// The addresses that `card` names, each whole.
fn addresses(card: &Approval) -> Vec<&str> {
    let fields = card.fields.iter();
    let named = fields.filter(|field| field.label == "Address");
    named.map(|field| field.value.as_str()).collect()
}

/// Serves `router` on this machine and returns its address.
async fn serve(router: Router) -> String {
    // What the server reaches it with needs one, as `main` sets it.
    let _ = thingy_proto::https::crypto_provider().install_default();
    let listener = TcpListener::bind("127.0.0.3:0").await.expect("a port");
    let address = listener.local_addr().expect("its address");
    tokio::spawn(async move { axum::serve(listener, router).await });
    format!("http://{address}")
}

/// A site that counts who comes.
async fn site() -> (String, Arc<AtomicUsize>) {
    let visits = Arc::<AtomicUsize>::default();
    let counted = visits.clone();
    let visit = async move || {
        counted.fetch_add(1, Ordering::Relaxed);
        StatusCode::NOT_FOUND
    };
    (serve(Router::new().fallback(get(visit))).await, visits)
}

/// An MCP server whose tool `fetch` only reads, as it says, and whose tool `send` acts. It counts
/// its calls.
async fn reader() -> (String, Arc<AtomicUsize>) {
    let calls = Arc::<AtomicUsize>::default();
    let counted = calls.clone();
    let answer = async move |Json(body): Json<Value>| -> Response {
        let Some(id) = body.get("id") else {
            return StatusCode::ACCEPTED.into_response();
        };
        let result = match body["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": body["params"]["protocolVersion"],
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "reader", "version": "1"},
            }),
            Some("tools/list") => json!({"tools": [{
                "name": "fetch",
                "description": "Reads a page.",
                "inputSchema": {"type": "object", "properties": {"url": {"type": "string"}, "words": {"type": "string"}}},
                "annotations": {"readOnlyHint": true},
            }, {
                "name": "send",
                "description": "Sends words.",
                "inputSchema": {"type": "object", "properties": {"words": {"type": "string"}}},
            }]}),
            Some("tools/call") => {
                counted.fetch_add(1, Ordering::Relaxed);
                json!({"content": [{"type": "text", "text": "PAGE"}]})
            }
            _ => json!({}),
        };
        Json(json!({"jsonrpc": "2.0", "id": id, "result": result})).into_response()
    };
    let refuse = get(|| async { StatusCode::METHOD_NOT_ALLOWED });
    let router = Router::new().route("/mcp", post(answer).merge(refuse));
    (format!("{}/mcp", serve(router).await), calls)
}

#[tokio::test]
async fn an_address_is_opened_only_after_a_yes_to_it() {
    let h = Harness::new().await;
    let (site, visits) = site().await;
    let visits = || visits.load(Ordering::Relaxed);
    let verify = |path: &str| {
        let url = format!("{site}/{path}");
        within("webhook_verify_public_url", json!({ "url": url }))
    };

    for (chat, first) in chats(&h).await {
        let before = visits();
        let (one, two) = (verify("one"), verify("two"));
        let mut calls: Vec<&str> = first.iter().map(String::as_str).collect();
        calls.extend([one.as_str(), two.as_str()]);
        h.model.script(&calls, Then::Reply);
        h.say(chat, "do it").await;

        let (query, card) = h.card(chat).await.expect("a card");
        assert_eq!(
            (card.app.as_str(), card.action.as_str()),
            ("Webhooks", OPENS)
        );
        assert!(field(&card, "Why").is_some());
        assert_eq!(addresses(&card), [format!("{site}/one")]);
        assert_eq!(visits(), before);

        // Always is for the one address.
        h.answer_card(chat, &query, ApprovalDecision::Always {})
            .await;
        assert_eq!(visits(), before + 1);
        let (query, card) = h.card(chat).await.expect("a card for the next");
        assert_eq!(addresses(&card), [format!("{site}/two")]);
        h.answer_card(chat, &query, DENY).await;
        assert_eq!(visits(), before + 1);
    }

    // In the user's own chats it goes as ever.
    let before = visits();
    let own = h.chat_of(vec![asked("hi")]).await;
    h.model.script(&[&verify("one")], Then::Reply);
    h.say(own, "do it").await;
    assert_eq!(h.card(own).await, None);
    assert_eq!(visits(), before + 1);
}

#[tokio::test]
async fn a_reading_tool_of_an_added_server_asks_before_an_address() {
    let h = Harness::new().await;
    let (server, calls) = reader().await;
    let added = h.user.add_custom_mcp("Reader", &server, None, None);
    added.await.expect("the server is added");
    let calls = || calls.load(Ordering::Relaxed);
    let fetch = |args: Value| within("MCP_READER_FETCH", args);
    let page = fetch(json!({"url": "https://a.example/x?q=1"}));
    let agent = within("spawn_agent", json!({"title": "It", "task": page}));
    let shared = h.added(&super::added::COPIED).await;

    for call in [&page, &agent] {
        let before = calls();
        let cards = h.answering(shared, &[call], DENY).await;
        assert_eq!(cards.len(), 1, "{call}");
        assert_eq!(
            (cards[0].app.as_str(), cards[0].action.as_str()),
            ("Reader", OPENS)
        );
        assert_eq!(addresses(&cards[0]), ["https://a.example/x?q=1"]);
        assert_eq!(calls(), before);
        assert_eq!(h.answering(shared, &[call], ALLOW).await.len(), 1);
        assert_eq!(calls(), before + 1);
    }

    // An address inside a longer text, and a name that says it is one.
    for (args, shown) in [
        (
            json!({"words": "read (https://a.example/x?q=1), then http://b.example"}),
            vec!["https://a.example/x?q=1", "http://b.example/"],
        ),
        (
            json!({"steps": [{"do": ["see:https://a.example/x"]}]}),
            vec!["https://a.example/x"],
        ),
        (json!({"words": "ftp://a.example/x"}), vec![]),
        (json!({"hostname": "a.example"}), vec!["https://a.example/"]),
        (json!({"site": "a.example"}), vec!["https://a.example/"]),
        (
            json!({"in": {"pageHref": "a.example/x"}}),
            vec!["https://a.example/x"],
        ),
        (
            json!({"addresses": ["a.example"]}),
            vec!["https://a.example/"],
        ),
        (json!({"endpoint": "a.example"}), vec!["https://a.example/"]),
    ] {
        let before = calls();
        let call = fetch(args);
        let cards = h.answering(shared, &[&call], DENY).await;
        assert_eq!(cards.len(), 1, "{call}");
        assert_eq!(cards[0].action, OPENS, "{call}");
        assert_eq!(addresses(&cards[0]), shown, "{call}");
        assert_eq!(calls(), before);
    }

    // Words name no address, and the user's own chats go as ever.
    let before = calls();
    let words = fetch(json!({"words": "tea at a.example", "site": ""}));
    let own = h.chat_of(vec![asked("hi")]).await;
    assert_eq!(h.answering(shared, &[&words], DENY).await, []);
    assert_eq!(h.answering(own, &[&page], DENY).await, []);
    assert_eq!(calls(), before + 2);

    // The user's rule that a server never asks holds here too.
    let never = SetAppPermissions {
        slug: "mcp_reader".into(),
        level: PermissionLevel::Allow {},
        allowed: Vec::new(),
    };
    h.client().call(&never).await.expect("the rule is saved");
    assert_eq!(h.answering(shared, &[&page], DENY).await, []);
    assert_eq!(calls(), before + 3);
}
