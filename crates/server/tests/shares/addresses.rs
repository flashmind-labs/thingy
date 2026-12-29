//! Web addresses that the assistant opens in a run that another person's text can
//! speak through: each waits for the user's OK, as the address can carry what the
//! assistant knows.

use super::{
    Harness, Setup, Then, asked,
    asks::{field, read},
    cards::{ALLOW, DENY, browser, within},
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
use thingy_server::protocol::{
    Approval, ApprovalDecision, PermissionLevel, SetAppPermissions, desktop::Request,
};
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
async fn the_card_shows_each_whole_address_as_a_browser_reads_it() {
    let h = Harness::with(Setup {
        web: true,
        ..Setup::default()
    })
    .await;
    let shared = h.added(&super::added::COPIED).await;
    let long = format!("https://a.example/x?q={}&n=1#part", "SECRET%20".repeat(100));
    let other_letters = "https://p\u{430}ges.example/a";
    let plain = "https://xn--pges-53d.example/a";
    let hidden = "https://a.example/\u{202E}x";
    let page = |url: &str| json!({ "url": url });

    for (tool, args, shown) in [
        ("web_scrape", page(&long), vec![long.as_str()]),
        (
            "web_scrape",
            page("a.example/x"),
            vec!["https://a.example/x"],
        ),
        ("web_map", page(other_letters), vec![plain]),
        (
            "web_crawl",
            page(hidden),
            vec!["https://a.example/%E2%80%AEx"],
        ),
        (
            "web_extract",
            json!({"urls": [long, other_letters], "prompt": "all"}),
            vec![long.as_str(), plain],
        ),
        (
            "send_image",
            json!({"images": [{"url": "https://me:SECRET@a.example/a.png"}, page(&long)]}),
            vec!["https://me:SECRET@a.example/a.png", long.as_str()],
        ),
        (
            "send_file",
            json!({ "source": page(&long) }),
            vec![long.as_str()],
        ),
        // As older calls gave it.
        ("send_file", page(&long), vec![long.as_str()]),
        (
            "show_products",
            json!({"products": [{"title": "Tea", "url": long, "image": "https://b.example/i"}]}),
            vec!["https://b.example/i", long.as_str()],
        ),
    ] {
        let card = h.card_of(shared, tool, args).await;
        assert_eq!(card.action, OPENS, "{tool}");
        assert_eq!(addresses(&card), shown, "{tool}");
        let hides = |text: &str| text.contains('\u{202E}');
        assert!(!card.fields.iter().any(|field| hides(&field.value)));
    }

    // What names no address goes on without a card.
    let written = within(
        "send_file",
        json!({"source": {"text": "hi"}, "name": "a.txt"}),
    );
    h.model.script(&[&written], Then::Reply);
    h.say(shared, "do it").await;
    assert_eq!(h.card(shared).await, None);
}

#[tokio::test]
async fn a_page_in_a_browser_waits_for_the_yes_while_the_turn_goes_on() {
    let dir = tempfile::tempdir().expect("a folder");
    let h = Harness::with(Setup {
        browser: Some(browser(dir.path())),
        ..Setup::default()
    })
    .await;
    let mac = h.link_mac().await;
    let shared = h.added(&super::added::COPIED).await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let opened = || {
        let log = std::fs::read_to_string(dir.path().join("log")).unwrap_or_default();
        let in_chrome = |request: &&Request| matches!(request, Request::BrowserOpen { .. });
        let chrome = mac.asked().iter().filter(in_chrome).count();
        (log.matches("shop.example").count(), chrome)
    };
    let url = json!({"url": "https://shop.example/pay?a=1"});
    let (server, chrome) = (
        within("browser_open", url.clone()),
        within("chrome_open", url),
    );
    let both = [server.as_str(), chrome.as_str()];

    let cards = h.answering(shared, &both, DENY).await;
    assert_eq!(opened(), (0, 0));
    let apps: Vec<&str> = cards.iter().map(|card| card.app.as_str()).collect();
    assert_eq!(apps, ["Browser", "Chrome"]);
    for card in &cards {
        assert_eq!(card.action, OPENS);
        assert_eq!(addresses(card), ["https://shop.example/pay?a=1"]);
    }

    assert_eq!(h.answering(shared, &both, ALLOW).await.len(), 2);
    assert_eq!(opened(), (1, 1));
    assert_eq!(h.answering(own, &both, DENY).await, []);
    assert_eq!(opened(), (2, 2));
}

#[tokio::test]
async fn a_skill_is_fetched_only_after_a_yes() {
    let h = Harness::new().await;
    let shared = h.added(&super::added::COPIED).await;
    // No fetch reaches this machine itself, so the skill never comes.
    let skill = within(
        "install_skill",
        json!({"url": "https://127.0.0.1:1/SKILL.md"}),
    );
    let cards = h.answering(shared, &[&skill], DENY).await;
    assert_eq!(cards.len(), 1);
    assert_eq!(addresses(&cards[0]), ["https://127.0.0.1:1/SKILL.md"]);
    assert!(h.last_result().contains("denied"));
    assert_eq!(h.answering(shared, &[&skill], ALLOW).await.len(), 1);
    assert!(h.last_result().contains("Not installed"));
}

#[tokio::test]
async fn agents_bots_and_scripts_ask_before_an_address_too() {
    let h = Harness::with(Setup {
        web: true,
        ..Setup::default()
    })
    .await;
    let bot = json!({"name": "Helper", "description": "D", "instructions": "I", "builtin_tools": ["web", "files"]});
    let home = h.chat_of(vec![asked("hi")]).await;
    h.say(home, &within("bot_create", bot)).await;
    let scrape = within("web_scrape", json!({"url": "https://a.example/x"}));
    let image = within(
        "send_image",
        json!({"images": [{"url": "https://a.example/x"}]}),
    );
    let script = "await tools.web_scrape({ url: 'https://a.example/x' });";

    for (chat, first) in chats(&h).await {
        for call in [
            within("spawn_agent", json!({"title": "It", "task": scrape})),
            within("spawn_agent", json!({"title": "It", "task": image})),
            within("bot_call", json!({"bot": "Helper", "task": scrape})),
            within("bot_call", json!({"bot": "Helper", "task": image})),
            within("js", json!({ "code": script })),
        ] {
            let mut calls: Vec<&str> = first.iter().map(String::as_str).collect();
            calls.push(&call);
            let cards = h.answering(chat, &calls, DENY).await;
            assert_eq!(cards.len(), 1, "{call}: {cards:?}");
            assert_eq!(cards[0].action, OPENS, "{call}");
            assert_eq!(addresses(&cards[0]), ["https://a.example/x"], "{call}");
        }
    }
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

/// Words that a card could cut, with a hidden character before the last.
fn long_words() -> String {
    format!("{}\u{202E}END", "word ".repeat(400))
}

/// `card` is of the action of the server `reader`, and shows whose text it is and all of it.
fn names_shared_text(card: &Approval) {
    assert_eq!(card.app, "Reader");
    assert!(card.action.ends_with(" from a shared chat"), "{card:?}");
    assert!(field(card, "Why").is_some_and(|why| why.contains("shared")));
    let shown = field(card, "Words").expect("the words");
    assert!(
        shown.len() > 2_000 && shown.ends_with("<U+202E>END"),
        "{shown}"
    );
}

#[tokio::test]
async fn an_apps_action_names_the_shared_text_and_no_yes_to_it_is_saved() {
    let h = Harness::new().await;
    let (server, calls) = reader().await;
    let added = h.user.add_custom_mcp("Reader", &server, None, None);
    added.await.expect("the server is added");
    let calls = || calls.load(Ordering::Relaxed);
    let send = within("MCP_READER_SEND", json!({ "words": long_words() }));
    let chats = chats(&h).await;
    let shared = chats[0].0;

    for (chat, first) in chats {
        let mut asks: Vec<&str> = first.iter().map(String::as_str).collect();
        asks.push(&send);

        // Each time it asks again, also after an answer that an older app can give.
        for (decision, for_session) in [
            (ApprovalDecision::Always {}, false),
            (ALLOW, true),
            (ALLOW, false),
        ] {
            let before = calls();
            h.model.script(&asks, Then::Reply);
            h.say(chat, "do it").await;
            let (query, card) = h.card(chat).await.expect("a card");
            names_shared_text(&card);
            assert_eq!(calls(), before);
            h.answer_card_for(chat, &query, decision, for_session).await;
            assert_eq!(calls(), before + 1);
        }
    }

    // Two calls in a reply have a card each.
    let before = calls();
    h.model
        .script(&[&[send.as_str(), &send].join("\n")], Then::Reply);
    h.say(shared, "do it").await;
    let (query, _) = h.card(shared).await.expect("a card");
    h.answer_card(shared, &query, ALLOW).await;
    assert_eq!(calls(), before + 1);
    let (query, _) = h.card(shared).await.expect("a card for the other");
    h.answer_card(shared, &query, DENY).await;
    assert_eq!(calls(), before + 1);

    // The user's own chats have the card as ever. A rule from there holds in all.
    let own = h.chat_of(vec![asked("hi")]).await;
    h.model.script(&[&send], Then::Reply);
    h.say(own, "do it").await;
    let (query, card) = h.card(own).await.expect("a card");
    assert_eq!(field(&card, "Why"), None);
    assert!(!card.action.contains("shared"), "{card:?}");
    h.answer_card(own, &query, ApprovalDecision::Always {})
        .await;
    assert_eq!(calls(), before + 2);
    assert_eq!(h.answering(shared, &[&send], DENY).await, []);
    assert_eq!(h.card(shared).await, None);
    assert_eq!(calls(), before + 3);
}

#[tokio::test]
async fn an_apps_action_of_an_agent_a_bot_and_a_script_is_allowed_once() {
    let h = Harness::new().await;
    let (server, calls) = reader().await;
    let added = h.user.add_custom_mcp("Reader", &server, None, None);
    added.await.expect("the server is added");
    let calls = || calls.load(Ordering::Relaxed);
    let words = json!({ "words": long_words() });
    let send = within("MCP_READER_SEND", words.clone());
    let script = format!("await tools.MCP_READER_SEND({words});");
    let bot = json!({"name": "Helper", "description": "D", "instructions": "I", "mcp_servers": ["mcp_reader"]});
    let home = h.chat_of(vec![asked("hi")]).await;
    h.say(home, &within("bot_create", bot)).await;
    let shared = h.added(&super::added::COPIED).await;

    for call in [
        within("spawn_agent", json!({"title": "It", "task": send})),
        within("bot_call", json!({"bot": "Helper", "task": send})),
        within("js", json!({ "code": script })),
    ] {
        for _ in 0..2 {
            let before = calls();
            let always = ApprovalDecision::Always {};
            let cards = h.answering(shared, &[&call], always).await;
            assert_eq!(cards.len(), 1, "{call}");
            names_shared_text(&cards[0]);
            assert_eq!(calls(), before + 1, "{call}");
        }
    }
}

#[tokio::test]
async fn a_routine_ends_on_the_card_of_an_address_and_a_yes_is_for_that_one() {
    let h = Harness::new().await;
    let (server, calls) = reader().await;
    let added = h.user.add_custom_mcp("Reader", &server, None, None);
    added.await.expect("the server is added");
    let calls = || calls.load(Ordering::Relaxed);
    let page = |url: &str| within("MCP_READER_FETCH", json!({ "url": url }));
    let shared = h.added(&super::added::COPIED).await;
    let own = h.chat_of(vec![asked("hi")]).await;

    let id = h.routine(own).await;
    let two = [page("https://a.example/x?q=1"), page("https://b.example")].join("\n");
    h.run_routine(own, &id, &[&read(shared), &two]).await;
    assert_eq!(calls(), 0);
    let (query, card) = h.card(own).await.expect("a card");
    assert_eq!(card.action, OPENS);
    assert_eq!(addresses(&card), ["https://a.example/x?q=1"]);
    // The user is there now, so the card for the other waits in the run.
    let cards = h.go_on(own, query, DENY).await;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(addresses(&cards[0]), ["https://b.example/"]);
    assert_eq!(calls(), 1);
}
