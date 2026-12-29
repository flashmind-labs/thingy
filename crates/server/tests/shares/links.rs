//! What a share link starts with, and the page behind it on the sender's own server.

use super::{
    Harness, Setup, Then, api_error, asked,
    asks::field,
    cards::{ALLOW, DENY, within},
    commands::chats,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures::future::{join_all, pending};
use iroh::SecretKey;
use reqwest::header::{self, HeaderMap};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, net::Ipv4Addr};
use tempfile::tempdir;
use thingy_server::{
    api::{http, web},
    protocol::{AddressProblem, ApiError, IncomingState, ListShares, NoShareAddress, OpenShare},
    push::Pulse,
};
use tokio::net::TcpListener;
use uuid::Uuid;

#[tokio::test]
async fn a_link_is_on_the_senders_address_and_outlives_it() {
    let sender = Harness::with(Setup {
        public_url: Some("https://example.com:8443/thingy/"),
        ..Setup::default()
    })
    .await;
    // The recipient needs no address of its own.
    let recipient = Harness::with(Setup {
        public_url: None,
        ..Setup::default()
    })
    .await;
    sender.knows(recipient.endpoint().addr());
    recipient.knows(sender.endpoint().addr());

    let (made, ticket) = sender.share_of("hi").await;
    let link = made.url.expect("a link");
    let start = "https://example.com:8443/thingy/s#";
    assert!(link.expose().starts_with(start));
    assert_eq!(link.expose(), ticket.web_url(&sender.address().await));

    let cleared = sender.app.set_public_url(None, sender.user.id()).await;
    cleared.expect("the address goes away");
    let open = OpenShare { link };
    recipient.client().call(&open).await.expect("it opens");
    let request = sender.request().await;
    sender.answer(request.id, true, None).await;
    recipient.incoming_in(IncomingState::Ready).await;
}

#[tokio::test]
async fn a_server_with_no_https_address_makes_no_link_and_says_so_with_the_preview() {
    let cases = [
        (None, AddressProblem::Missing, "public https address"),
        (
            Some("http://chat.example.com"),
            AddressProblem::NotHttps,
            "starts with https://",
        ),
        (
            Some("https://ana:word@chat.example.com"),
            AddressProblem::NotHttps,
            "no user name",
        ),
    ];

    join_all(cases.map(async |(public_url, problem, says)| {
        let h = Harness::with(Setup {
            public_url,
            ..Setup::default()
        })
        .await;
        let chat = h.chat_of(vec![asked("hi")]).await;
        let told = |can_set| Some(NoShareAddress { problem, can_set });
        assert_eq!(h.preview(chat).await.no_address, told(true));
        let other = h.app.no_share_address(&*h.other().await).await;
        assert_eq!(other.expect("the settings"), told(false));

        let ana = Uuid::new_v4();
        let mut db = h.db.connection().await.expect("a connection");
        sqlx::query("INSERT INTO share_people (id, user_id, key, name) VALUES ($1, $2, $3, 'Ana')")
            .bind(ana)
            .bind(h.user.id())
            .bind(&SecretKey::generate().public().as_bytes()[..])
            .execute(&mut db)
            .await
            .expect("a saved person");

        for person in [None, Some(ana)] {
            let make = h.make(chat, person).await;
            let refusal = api_error(h.client().call(&make).await);
            assert!(
                matches!(&refusal, ApiError::BadRequest { message } if message.contains(says)),
                "{refusal:?}"
            );
        }

        assert!(
            h.client()
                .call(&ListShares {})
                .await
                .expect("none")
                .is_empty()
        );

        let set = Some("https://chat.example.com".to_owned());
        let set = h.app.set_public_url(set, h.user.id()).await;
        set.expect("an address");
        assert_eq!(h.preview(chat).await.no_address, None);
        h.share(chat, Some(ana)).await;
    }))
    .await;
}

#[tokio::test]
async fn the_assistant_changes_the_address_of_links_only_after_a_yes() {
    let h = Harness::new().await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let [shared, reads] = chats(&h).await;

    for (at, (chat, first)) in [shared, reads, (own, Vec::new())].into_iter().enumerate() {
        let before = h.app.public_url();
        let url = format!("https://new-{at}.example.com");
        let set = within("webhook_set_public_url", json!({ "url": url }));
        let mut calls: Vec<&str> = first.iter().map(String::as_str).collect();
        calls.extend([set.as_str(), set.as_str()]);
        h.model.script(&calls, Then::Reply);
        h.say(chat, "do it").await;

        let (query, card) = h.card(chat).await.expect("a card");
        assert_eq!(field(&card, "Public URL"), Some(url.as_str()));
        h.answer_card(chat, &query, DENY).await;
        assert_eq!(h.app.public_url(), before);

        let (query, _) = h.card(chat).await.expect("a card for the next");
        h.answer_card(chat, &query, ALLOW).await;
        assert_eq!(h.app.public_url(), Some(url));
    }
}

/// What a browser gets for `url`, without when it was sent.
async fn get(url: String) -> (HeaderMap, String) {
    let client = thingy_proto::https::client().build().expect("a client");
    let answer = client.get(&url).send().await.expect("an answer");
    assert!(answer.status().is_success(), "{url}: {}", answer.status());
    let mut headers = answer.headers().clone();
    headers.remove(header::DATE);
    (headers, answer.text().await.expect("the page"))
}

#[tokio::test]
async fn every_server_answers_a_share_link_with_the_same_locked_page() {
    let h = Harness::new().await;
    let without_web = h.apps.url().to_owned();
    let dir = tempdir().expect("a folder");
    fs::write(dir.path().join("web.html"), "<html>web app</html>").expect("the web app");
    let service = http::service(h.app.clone(), &h.setup.key, Pulse::manual()).await;
    let service = service.expect("the service");
    let service = service.merge(web::routes(dir.path().to_owned()));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await;
    let listener = listener.expect("a port");
    let with_web = format!("http://{}", listener.local_addr().expect("its address"));
    tokio::spawn(http::serve(listener, service, pending()));

    let (headers, page) = get(format!("{without_web}/s")).await;
    // A share in the server, a query and a slash change nothing.
    h.share_of("hi").await;

    for url in [&without_web, &with_web] {
        for path in ["/s", "/s/", "/s?x=1"] {
            let answer = get(format!("{url}{path}")).await;
            assert_eq!(answer, (headers.clone(), page.clone()), "{path}");
        }
    }
    assert!(get(format!("{with_web}/sx")).await.1.contains("web app"));

    let header = |name: &str| headers[name].to_str().expect("text");
    assert_eq!(header("content-type"), "text/html; charset=utf-8");
    assert_eq!(header("referrer-policy"), "no-referrer");
    assert_eq!(header("x-content-type-options"), "nosniff");
    assert_eq!(header("cache-control"), "no-store, no-transform");
    let hash = |tag: &str| {
        let (_, rest) = page.split_once(&format!("<{tag}>")).expect("the tag");
        let (body, rest) = rest.split_once(&format!("</{tag}>")).expect("its end");
        assert!(!rest.contains(&format!("<{tag}")), "one {tag}");
        format!("'sha256-{}'", STANDARD.encode(Sha256::digest(body)))
    };
    let policy = format!(
        "default-src 'none'; script-src {}; style-src {}; img-src data:; connect-src 'none'; \
         frame-ancestors 'none'; form-action 'none'; base-uri 'none'",
        hash("script"),
        hash("style")
    );
    assert_eq!(header("content-security-policy"), policy);
}
