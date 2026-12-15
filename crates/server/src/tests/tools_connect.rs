use super::*;
use crate::{
    api::peer,
    protocol::desktop::{DESKTOP_ALPN, read_frame, write_frame},
    store::TestDb,
};
use flashmind::core::CancellationToken;
use iroh::{Endpoint, SecretKey};

async fn call(tool: &ConnectAppTool, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call", args, None, &cancel))
        .await
        .expect("the tool runs")
}

/// The server's end of a link to a fake Mac that answers one request with
/// `reply` and hands over what it was asked.
async fn fake_mac(
    reply: Reply,
) -> (
    Connection,
    tokio::task::JoinHandle<Option<Request>>,
    (Endpoint, Endpoint),
) {
    let server = peer::bind_local(SecretKey::generate(), 0)
        .await
        .expect("the server's endpoint binds");
    server.set_alpns(vec![DESKTOP_ALPN.to_vec()]);
    let mac = peer::bind_local(SecretKey::generate(), 0)
        .await
        .expect("the Mac's endpoint binds");
    let (dialed, accepted) = tokio::join!(mac.connect(server.addr(), DESKTOP_ALPN), async {
        server
            .accept()
            .await
            .expect("an incoming link")
            .await
            .expect("the link")
    });
    let dialed = dialed.expect("the Mac dials");
    let asked = tokio::spawn(async move {
        let (mut send, mut recv) = dialed.accept_bi().await.ok()?;
        let request = read_frame::<Request>(&mut recv).await.ok()??;
        write_frame(&mut send, &reply).await.ok()?;
        let _ = send.finish();
        // Holds the link until the server finished its side.
        let _ = read_frame::<Request>(&mut recv).await;
        Some(request)
    });
    (accepted, asked, (server, mac))
}

#[tokio::test]
async fn an_unknown_app_is_refused() {
    let db = TestDb::new().await.expect("a test database");
    let user = User::for_test(db.store().await.expect("a store"), "alice");
    let tool = ConnectAppTool {
        user,
        desktop: None,
    };

    let refused = call(&tool, json!({ "slug": "myspace" })).await;
    assert!(!refused.is_success());
    assert_eq!(
        tool.humanize(&json!({ "slug": "fastmail" })),
        "Connecting Fastmail…"
    );
    assert_eq!(
        tool.humanize(&json!({ "slug": "fastmail", "add": true })),
        "Adding a Fastmail account…"
    );
}

#[tokio::test]
async fn fastmail_without_a_mac_says_how_to_connect() {
    let db = TestDb::new().await.expect("a test database");
    let user = User::for_test(db.store().await.expect("a store"), "alice");
    let tool = ConnectAppTool {
        user,
        desktop: None,
    };

    let told = call(&tool, json!({ "slug": "fastmail" })).await;
    assert!(told.is_success(), "{}", told.output());
    assert!(
        told.output().contains("no Mac is linked"),
        "{}",
        told.output()
    );
}

#[tokio::test]
async fn a_composio_app_on_a_server_without_composio_cannot_connect() {
    let db = TestDb::new().await.expect("a test database");
    let user = User::for_test(db.store().await.expect("a store"), "alice");
    let tool = ConnectAppTool {
        user,
        desktop: None,
    };

    let refused = call(&tool, json!({ "slug": "gmail" })).await;
    assert!(!refused.is_success());
    assert!(
        refused.output().contains("not set up"),
        "{}",
        refused.output()
    );
}

#[tokio::test]
async fn fastmail_signs_in_on_the_mac_without_a_session() {
    let db = TestDb::new().await.expect("a test database");
    let user = User::for_test(db.store().await.expect("a store"), "alice");
    let (connection, asked, _endpoints) = fake_mac(Reply::Done {
        detail: "Connected.".into(),
    })
    .await;
    let tool = ConnectAppTool {
        user,
        desktop: Some(connection),
    };

    let connected = call(&tool, json!({ "slug": "fastmail", "add": true })).await;
    assert!(connected.is_success(), "{}", connected.output());
    assert!(connected.output().starts_with("Connected Fastmail."));
    // Nothing is connected yet, so add signs in the first account.
    assert_eq!(
        asked.await.expect("the fake Mac ran"),
        Some(Request::ConnectApp {
            slug: "fastmail".into(),
            add: false,
        })
    );
}

#[tokio::test]
async fn a_failed_sign_in_on_the_mac_says_why() {
    let db = TestDb::new().await.expect("a test database");
    let user = User::for_test(db.store().await.expect("a store"), "alice");
    let (connection, _asked, _endpoints) = fake_mac(Reply::Failed {
        reason: "sign-in was cancelled".into(),
        missing: None,
    })
    .await;
    let tool = ConnectAppTool {
        user,
        desktop: Some(connection),
    };

    let failed = call(&tool, json!({ "slug": "fastmail" })).await;
    assert!(!failed.is_success());
    assert!(
        failed.output().contains("sign-in was cancelled"),
        "{}",
        failed.output()
    );
}
