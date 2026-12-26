use super::*;
use crate::{
    apps::{
        mcp::{CALL_TIMEOUT, NoAnswer},
        permissions::ServerHint,
    },
    protocol::PermissionLevel,
    protocol::{ApiError, MCP_APP_CALLBACK, McpAuth, McpTransport, McpTransportInfo},
    store::{AppPermissionRow, CustomMcp, TestDb},
};
use flashmind::{core::CancellationToken, types::tool::ToolContext};
use secrecy::SecretString;
use serde_json::json;
use tokio::{net::TcpListener, sync::mpsc};

#[tokio::test]
async fn fastmail_accounts_are_listed_picked_and_removed() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    assert!(user.app_accounts("fastmail").await.unwrap().is_empty());
    for (name, address) in [
        ("fastmail", "me@example.com"),
        ("fastmail-2", "work@example.com"),
    ] {
        user.save_mcp_credentials(name, json!({"client_id": "c"}))
            .await
            .unwrap();
        user.store
            .set_mcp_address(&user.key, name, Some(address))
            .await
            .unwrap();
    }
    // A sign-in that never finished is not an account.
    user.save_mcp_config("fastmail-3", json!({})).await.unwrap();

    let accounts = user.app_accounts("fastmail").await.unwrap();
    let ids: Vec<&str> = accounts.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["fastmail", "fastmail-2"]);
    assert_eq!(accounts[1].address.as_deref(), Some("work@example.com"));
    assert_eq!(
        user.mcp_connected().await.unwrap(),
        HashSet::from(["fastmail".to_owned()])
    );
    assert_eq!(user.fastmail_server(None).await.unwrap(), "fastmail");
    assert_eq!(
        user.fastmail_server(Some("Work@example.com"))
            .await
            .unwrap(),
        "fastmail-2"
    );
    assert!(user.fastmail_server(Some("x@example.com")).await.is_err());

    let error = user
        .remove_app_account("fastmail", "mcp_x")
        .await
        .unwrap_err();
    assert!(matches!(error, ApiError::NotFound {}));
    user.remove_app_account("fastmail", "fastmail")
        .await
        .unwrap();
    // The other account becomes the default.
    assert_eq!(user.fastmail_server(None).await.unwrap(), "fastmail-2");
    assert!(
        user.apps()
            .await
            .unwrap()
            .iter()
            .any(|a| a.slug == "fastmail" && a.connected)
    );

    user.disconnect_app("fastmail").await.unwrap();
    assert!(user.app_accounts("fastmail").await.unwrap().is_empty());
    assert!(user.mcp_servers().await.unwrap().is_empty());
}

#[tokio::test]
async fn every_tool_of_an_added_server_is_on_until_turned_off() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let custom = CustomMcp {
        url: "https://notes.example.com/mcp".to_owned(),
        label: "Notes".to_owned(),
        sign_in: false,
        tools_off: Vec::new(),
        transport: crate::apps::custom_mcp::Transport::Http {
            proxy: None,
            auth: crate::apps::custom_mcp::Auth::None,
        },
        icon_url: Some("https://notes.example.com/icon.svg".to_owned()),
    };
    assert!(
        user.store
            .add_custom_mcp(&user.key, "mcp_notes", &custom)
            .await
            .unwrap()
    );
    let cached: Vec<Value> = (0..40)
        .map(|i| json!({"name": format!("tool_{i}"), "input_schema": {"type": "object"}}))
        .collect();
    user.save_mcp_config(
        "mcp_notes",
        json!({"name": "mcp_notes", "cached_tools": cached}),
    )
    .await
    .unwrap();

    let list = user.list_mcp_tools("mcp_notes").await.unwrap();
    assert_eq!(list.tools.len(), 40);
    assert!(list.tools.iter().all(|tool| tool.enabled));
    assert_eq!(list.limit, 40);
    assert_eq!(user.mcp_tools().await.tools.len(), 40);

    let list = user
        .set_mcp_tool("mcp_notes", "tool_0", false)
        .await
        .unwrap();
    assert!(!list.tools[0].enabled);
    assert_eq!(user.mcp_tools().await.tools.len(), 39);
    user.set_mcp_tool("mcp_notes", "tool_39", false)
        .await
        .unwrap();
    let list = user
        .set_mcp_tool("mcp_notes", "tool_0", true)
        .await
        .unwrap();
    assert!(list.tools[0].enabled);
    assert!(!list.tools[39].enabled);

    let servers = user.list_custom_mcp().await.unwrap();
    assert_eq!(servers[0].tools.len(), 39);
    assert!(!servers[0].tools.contains(&"tool_39".to_owned()));
    assert_eq!(
        servers[0].icon_url.as_deref(),
        Some("https://notes.example.com/icon.svg")
    );
    assert!(matches!(
        user.set_mcp_tool("mcp_notes", "nope", true).await,
        Err(ApiError::NotFound {})
    ));
}

#[tokio::test]
async fn an_added_servers_hints_are_kept_with_its_cached_tools() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let custom = CustomMcp {
        url: "https://notes.example.com/mcp".to_owned(),
        label: "Notes".to_owned(),
        sign_in: false,
        tools_off: Vec::new(),
        transport: crate::apps::custom_mcp::Transport::Http {
            proxy: None,
            auth: crate::apps::custom_mcp::Auth::None,
        },
        icon_url: None,
    };
    assert!(
        user.store
            .add_custom_mcp(&user.key, "mcp_notes", &custom)
            .await
            .unwrap()
    );
    let schema = json!({"type": "object"});
    user.save_mcp_config(
        "mcp_notes",
        json!({"name": "mcp_notes", "cached_tools": [
            {"name": "search_pages", "input_schema": schema,
             "annotations": {"read_only_hint": true}},
            {"name": "delete_page", "input_schema": schema,
             "annotations": {"destructive_hint": true}},
            // Cached before hints were kept: a write, as before.
            {"name": "create_page", "input_schema": schema},
            // Off, so the agent never gets it and its hint is not kept.
            {"name": "list_pages", "input_schema": schema,
             "annotations": {"read_only_hint": true}},
        ]}),
    )
    .await
    .unwrap();
    user.set_mcp_tool("mcp_notes", "list_pages", false)
        .await
        .unwrap();

    let mcp = user.mcp_tools().await;
    assert_eq!(mcp.tools.len(), 3);
    let mut said: Vec<(String, ServerHint)> = mcp
        .said
        .iter()
        .map(|(tool, hint)| (tool.as_ref().to_owned(), *hint))
        .collect();
    said.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        said,
        [
            ("MCP_NOTES_DELETE_PAGE".to_owned(), ServerHint::Destructive),
            ("MCP_NOTES_SEARCH_PAGES".to_owned(), ServerHint::ReadOnly),
        ]
    );
}

/// Adds real public servers, one open and one behind OAuth; needs the network.
#[tokio::test]
#[ignore]
async fn added_servers_connect_or_ask_to_sign_in() {
    // The server's endpoint installs it on startup; a test has none.
    let _ = thingy_proto::https::crypto_provider().install_default();
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");

    let open = user
        .add_custom_mcp("DeepWiki", "https://mcp.deepwiki.com/mcp", None, None)
        .await
        .unwrap();
    assert!(open.auth_url.is_none(), "{open:?}");
    assert!(
        open.server.connected && !open.server.tools.is_empty(),
        "{open:?}"
    );
    let names: Vec<String> = user
        .mcp_tools()
        .await
        .tools
        .iter()
        .map(|tool| tool.name().to_owned())
        .collect();
    assert!(
        names.iter().any(|name| name.starts_with("MCP_DEEPWIKI_")),
        "{names:?}"
    );
    let tools = user.mcp_tools().await.tools;
    let structure = tools
        .iter()
        .find(|tool| tool.name() == "MCP_DEEPWIKI_READ_WIKI_STRUCTURE")
        .expect("DeepWiki lists its wiki structure tool");
    let cancel = CancellationToken::new();
    let args = json!({"repoName": "tokio-rs/tokio"});
    let result = structure
        .execute(ToolContext::new("call", args, None, &cancel))
        .await
        .unwrap();
    assert!(
        result.is_success() && result.output().to_lowercase().contains("tokio"),
        "{result:?}"
    );

    let oauth = user
        .add_custom_mcp(
            "Linear",
            "https://mcp.linear.app/mcp",
            None,
            Some("http://127.0.0.1:47123/mcp/callback"),
        )
        .await
        .unwrap();
    let auth = oauth.auth_url.expect("Linear asks to sign in");
    assert!(!oauth.server.connected && oauth.server.sign_in);
    assert!(
        auth.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A47123%2Fmcp%2Fcallback"),
        "{auth}"
    );

    let refused = user
        .add_custom_mcp("Router", "http://192.168.1.1/mcp", None, None)
        .await;
    assert!(refused.is_err());

    assert_eq!(user.list_custom_mcp().await.unwrap().len(), 2);
    user.remove_custom_mcp(&open.server.id).await.unwrap();
    user.remove_custom_mcp(&oauth.server.id).await.unwrap();
    assert!(user.list_custom_mcp().await.unwrap().is_empty());
}

/// A Fastmail that never answers, reporting each connection on the channel.
async fn silent_fastmail() -> (String, mpsc::UnboundedReceiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let (reached, reaching) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut held = Vec::new();

        while let Ok((stream, _)) = listener.accept().await {
            held.push(stream);

            if reached.send(()).is_err() {
                break;
            }
        }
    });
    (url, reaching)
}

#[tokio::test]
async fn a_silent_fastmail_holds_up_nothing_else() {
    // Another test may have installed a provider first, which is just as good.
    let _ = thingy_proto::https::crypto_provider().install_default();
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let (url, mut reaching) = silent_fastmail().await;
    user.mcp.point_at(&url);
    user.save_mcp_credentials(FASTMAIL, json!({"client_id": "c"}))
        .await
        .unwrap();
    user.store
        .set_mcp_address(&user.key, FASTMAIL, Some("me@example.com"))
        .await
        .unwrap();
    // The second account's address is not known yet.
    user.save_mcp_credentials("fastmail-2", json!({"client_id": "c"}))
        .await
        .unwrap();

    // The call starts its timeout before anything reaches Fastmail.
    let call = tokio::spawn({
        let user = user.clone();
        async move { user.call_fastmail(None, "search_email", json!({})).await }
    });
    reaching.recv().await.unwrap();
    let stuck = user.mcp_registry().await;

    // What the Fastmail page and a run ask for answers meanwhile.
    let accounts = user.app_accounts(FASTMAIL).await.unwrap();
    assert_eq!(accounts.len(), 2);
    let app = crate::apps::catalog_app(FASTMAIL).unwrap();
    let page =
        crate::apps::permissions::app_permissions(app, &[], &user.app_rules().await.unwrap());
    assert!(page.actions.iter().any(|a| a.tool == "FASTMAIL_SEND_EMAIL"));
    assert!(
        user.apps()
            .await
            .unwrap()
            .iter()
            .any(|a| a.slug == FASTMAIL && a.connected)
    );
    user.mcp_tools().await;
    assert!(!call.is_finished(), "Fastmail answered after all");

    // The stuck call gives up on its own, and the next one starts afresh.
    tokio::time::pause();
    tokio::time::advance(CALL_TIMEOUT).await;
    let error = call.await.unwrap().unwrap_err();
    tokio::time::resume();
    assert!(error.downcast_ref::<NoAnswer>().is_some(), "{error:#}");
    assert!(!Arc::ptr_eq(&stuck, &user.mcp_registry().await));
    // Disconnecting does not wait on it either.
    user.disconnect_app(FASTMAIL).await.unwrap();
    assert!(user.app_accounts(FASTMAIL).await.unwrap().is_empty());
}

#[tokio::test]
async fn sign_ins_come_back_to_the_apps_loopback_or_its_link() {
    assert_eq!(
        custom::sign_in_redirect(Some("http://127.0.0.1:47123/mcp/callback")).unwrap(),
        "http://127.0.0.1:47123/mcp/callback"
    );
    assert_eq!(custom::sign_in_redirect(None).unwrap(), MCP_APP_CALLBACK);
    for refused in [
        "https://example.com/oauth/callback",
        "http://192.168.1.2:47123/mcp/callback",
        "http://127.0.0.1/mcp/callback",
    ] {
        assert!(
            custom::sign_in_redirect(Some(refused)).is_err(),
            "{refused}"
        );
    }

    // A bad redirect is refused before anything is saved.
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let added = user
        .add_custom_mcp(
            "Notes",
            "https://example.com/mcp",
            None,
            Some("https://example.com/cb"),
        )
        .await;
    assert!(
        matches!(added, Err(ApiError::BadRequest { .. })),
        "{added:?}"
    );
    assert!(user.list_custom_mcp().await.unwrap().is_empty());
}

/// A streamable HTTP MCP server with one tool that answers only `Bearer secret-token`, counting
/// the requests that carried it.
async fn token_server() -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    guarded_server("127.0.0.1", "authorization", "Bearer secret-token").await
}

/// `token_server`, on loopback `ip`, answering only requests whose header `name` is `expected`.
async fn guarded_server(
    ip: &str,
    name: &'static str,
    expected: &'static str,
) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode, header},
        response::{IntoResponse, Response},
        routing::post,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let seen = Arc::new(AtomicUsize::new(0));
    let counted = seen.clone();
    let answer = move |headers: HeaderMap, Json(body): Json<Value>| {
        let seen = counted.clone();
        async move {
            let given = headers.get(name).and_then(|value| value.to_str().ok());
            if given != Some(expected) {
                return (
                    StatusCode::UNAUTHORIZED,
                    [(header::WWW_AUTHENTICATE, "Bearer")],
                )
                    .into_response();
            }

            seen.fetch_add(1, Ordering::SeqCst);
            let Some(id) = body.get("id").cloned() else {
                return StatusCode::ACCEPTED.into_response();
            };
            // Stripe rejects initialize when the advertised version removed it.
            if body["method"] == "initialize" && body["params"]["protocolVersion"] == "2026-07-28" {
                return (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({
                        "jsonrpc": "2.0", "id": id,
                        "error": {"code": -32600, "message": "Invalid initialize version"}
                    })),
                )
                    .into_response();
            }

            let result = match body["method"].as_str() {
                Some("initialize") => json!({
                    "protocolVersion": body["params"]["protocolVersion"],
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "stub", "version": "1"},
                }),
                Some("tools/list") => json!({"tools": [{
                    "name": "echo",
                    "description": "Says hello",
                    "inputSchema": {"type": "object"},
                }]}),
                Some("tools/call") => json!({"content": [{"type": "text", "text": "hello"}]}),
                _ => json!({}),
            };
            let reply: Response =
                Json(json!({"jsonrpc": "2.0", "id": id, "result": result})).into_response();
            reply
        }
    };
    let app = Router::new().route(
        "/mcp",
        post(answer).get(|| async { StatusCode::METHOD_NOT_ALLOWED }),
    );
    let listener = TcpListener::bind(format!("{ip}:0")).await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, seen)
}

#[tokio::test]
async fn a_server_added_with_a_token_sends_it_on_every_call() {
    use std::sync::atomic::Ordering;

    // Another test may have installed a provider first, which is just as good.
    let _ = thingy_proto::https::crypto_provider().install_default();
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let (url, seen) = token_server().await;

    // Without a token the server offers no sign-in Thingy can use.
    let bare = user.add_custom_mcp("Stub", &url, None, None).await;
    assert!(matches!(bare, Err(ApiError::BadRequest { .. })), "{bare:?}");

    let wrong = user
        .add_custom_mcp("Stub", &url, Some(SecretString::from("nope")), None)
        .await;
    let Err(ApiError::BadRequest { message }) = wrong else {
        panic!("{wrong:?}");
    };
    assert!(message.contains("refused the token"), "{message}");
    assert!(user.list_custom_mcp().await.unwrap().is_empty());

    let added = user
        .add_custom_mcp(
            "Stub",
            &url,
            Some(SecretString::from(" secret-token ")),
            None,
        )
        .await
        .unwrap();
    assert!(added.auth_url.is_none());
    assert!(added.server.connected && !added.server.sign_in);
    assert_eq!(added.server.tools, ["echo"]);
    // The token is not kept with the server's cached tools.
    let row = user.custom_row(&added.server.id).await.unwrap();
    assert!(!row.config.to_string().contains("secret-token"));

    // A tool call on a fresh registry connects with the saved token again.
    user.reconnect_custom_mcp(&added.server.id, None)
        .await
        .unwrap();
    let before = seen.load(Ordering::SeqCst);
    let tools = user.mcp_tools().await.tools;
    let echo = tools
        .iter()
        .find(|tool| tool.name() == "MCP_STUB_ECHO")
        .unwrap();
    let cancel = CancellationToken::new();
    assert_eq!(echo.timeout_secs(), Some(30));
    let result = echo
        .execute(ToolContext::new("call", json!({}), None, &cancel))
        .await
        .unwrap();
    assert!(result.is_success(), "{result:?}");
    assert_eq!(result.output(), "hello");
    assert!(seen.load(Ordering::SeqCst) > before);
}

/// An added server with no sign-in, as the store keeps it.
fn notes_server(label: &str, auth: crate::apps::custom_mcp::Auth) -> CustomMcp {
    CustomMcp {
        url: "https://notes.example.com/mcp".to_owned(),
        label: label.to_owned(),
        sign_in: false,
        tools_off: Vec::new(),
        transport: crate::apps::custom_mcp::Transport::Http { proxy: None, auth },
        icon_url: None,
    }
}

#[tokio::test]
async fn renaming_an_added_server_keeps_its_id_and_tool_names() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    for (name, label) in [("mcp_notes", "Notes"), ("mcp_todo", "Todo")] {
        let custom = notes_server(label, crate::apps::custom_mcp::Auth::None);
        user.store
            .add_custom_mcp(&user.key, name, &custom)
            .await
            .unwrap();
    }
    user.save_mcp_config(
        "mcp_notes",
        json!({"name": "mcp_notes", "cached_tools": [{"name": "find", "input_schema": {"type": "object"}}]}),
    )
    .await
    .unwrap();

    let renamed = user
        .rename_custom_mcp("mcp_notes", "  Work notes ")
        .await
        .unwrap();
    assert_eq!(renamed.id, "mcp_notes");
    assert_eq!(renamed.name, "Work notes");
    assert_eq!(renamed.tools, ["find"]);
    let listed = user.list_custom_mcp().await.unwrap();
    assert_eq!(listed[0].name, "Work notes");
    let tools = user.mcp_tools().await.tools;
    let find = tools
        .iter()
        .find(|tool| tool.name() == "MCP_NOTES_FIND")
        .unwrap();
    assert!(
        find.description().contains("Work notes"),
        "{}",
        find.description()
    );

    // Any script's letters make a name; the id does not follow it.
    let renamed = user.rename_custom_mcp("mcp_notes", "日記").await.unwrap();
    assert_eq!(
        (renamed.id.as_str(), renamed.name.as_str()),
        ("mcp_notes", "日記")
    );
    // Its own name, in another case, is not taken.
    user.rename_custom_mcp("mcp_notes", "work NOTES")
        .await
        .unwrap();

    for (name, wanted) in [
        ("", "1 to 60 characters"),
        ("   ", "1 to 60 characters"),
        (&"x".repeat(61), "1 to 60 characters"),
        ("!!!", "letter or digit"),
        ("todo", "already have a server called todo"),
    ] {
        let failed = user.rename_custom_mcp("mcp_notes", name).await;
        let Err(ApiError::BadRequest { message }) = failed else {
            panic!("{name:?}: {failed:?}");
        };
        assert!(message.contains(wanted), "{name:?}: {message}");
    }
    assert_eq!(
        user.custom_row("mcp_notes")
            .await
            .unwrap()
            .custom
            .unwrap()
            .label,
        "work NOTES"
    );

    for id in ["mcp_nope", "fastmail", "notes"] {
        let failed = user.rename_custom_mcp(id, "Other").await;
        assert!(
            matches!(failed, Err(ApiError::NotFound {})),
            "{id}: {failed:?}"
        );
    }
    let bob = User::for_test(store, "bob");
    let failed = bob.rename_custom_mcp("mcp_notes", "Mine").await;
    assert!(matches!(failed, Err(ApiError::NotFound {})), "{failed:?}");
}

#[tokio::test]
async fn a_new_bearer_token_replaces_the_old_one_and_reconnects() {
    use crate::protocol::{McpAuthInfo, McpTransportInfo, SecretText};
    use std::sync::atomic::Ordering;

    let _ = thingy_proto::https::crypto_provider().install_default();
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let (url, seen) = guarded_server("127.0.0.10", "authorization", "Bearer new-token").await;
    let old = notes_server(
        "Stub",
        crate::apps::custom_mcp::Auth::Bearer(SecretString::from("old-token")),
    );
    let old = CustomMcp { url, ..old };
    user.store
        .add_custom_mcp(&user.key, "mcp_stub", &old)
        .await
        .unwrap();

    let changed = user
        .set_custom_mcp_auth(
            "mcp_stub",
            McpAuth::Bearer {
                token: SecretText::new("new-token"),
            },
            None,
        )
        .await
        .unwrap();
    assert!(changed.server.connected);
    assert_eq!(
        changed.server.transport,
        Some(McpTransportInfo::Http {
            proxy: None,
            rayfish: false,
            auth: McpAuthInfo::Bearer
        })
    );
    let row = user.custom_row("mcp_stub").await.unwrap();
    let kept = row.custom.unwrap().transport.to_stored().to_string();
    assert!(!kept.contains("old-token"), "{kept}");
    assert!(!row.config.to_string().contains("new-token"));

    let before = seen.load(Ordering::SeqCst);
    let tools = user.mcp_tools().await.tools;
    let echo = tools
        .iter()
        .find(|tool| tool.name() == "MCP_STUB_ECHO")
        .unwrap();
    let cancel = CancellationToken::new();
    assert_eq!(echo.timeout_secs(), Some(30));
    let result = echo
        .execute(ToolContext::new("call", json!({}), None, &cancel))
        .await
        .unwrap();
    assert!(result.is_success(), "{result:?}");
    assert!(seen.load(Ordering::SeqCst) > before);
}

/// A streamable HTTP MCP server, open to all, that lists the tools `tools` holds now and answers
/// a call to any other tool with `Unknown tool`, as servers built with the Python SDK do. Each
/// test binds its own loopback `ip`, since the call limits are per host.
async fn changing_server(ip: &str, tools: Arc<std::sync::Mutex<Vec<&'static str>>>) -> String {
    use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::post};

    let answer = move |Json(body): Json<Value>| {
        let tools = tools.clone();
        async move {
            let Some(id) = body.get("id").cloned() else {
                return StatusCode::ACCEPTED.into_response();
            };
            let listed = tools.lock().unwrap().clone();
            let result = match body["method"].as_str() {
                Some("initialize") => json!({
                    "protocolVersion": body["params"]["protocolVersion"],
                    "capabilities": {"tools": {"listChanged": true}},
                    "serverInfo": {"name": "stub", "version": "1"},
                }),
                Some("tools/list") => json!({"tools": listed
                    .iter()
                    .map(|name| json!({"name": name, "inputSchema": {"type": "object"}}))
                    .collect::<Vec<_>>()}),
                Some("tools/call") => {
                    let name = body["params"]["name"].as_str().unwrap_or_default();
                    if listed.contains(&name) {
                        json!({"content": [{"type": "text", "text": "done"}]})
                    } else {
                        json!({
                            "content": [{"type": "text", "text": format!("Unknown tool: {name}")}],
                            "isError": true,
                        })
                    }
                }
                _ => json!({}),
            };
            Json(json!({"jsonrpc": "2.0", "id": id, "result": result})).into_response()
        }
    };
    let app = Router::new().route(
        "/mcp",
        post(answer).get(|| async { StatusCode::METHOD_NOT_ALLOWED }),
    );
    let listener = TcpListener::bind((ip, 0)).await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

#[tokio::test]
async fn connecting_again_refreshes_the_tools_and_keeps_the_users_choices() {
    let _ = thingy_proto::https::crypto_provider().install_default();
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let tools = Arc::new(std::sync::Mutex::new(vec!["search", "write"]));
    let url = changing_server("127.0.0.2", tools.clone()).await;

    let added = user.add_custom_mcp("Stub", &url, None, None).await.unwrap();
    let id = added.server.id;
    assert_eq!(added.server.tools, ["search", "write"]);
    user.set_mcp_tool(&id, "write", false).await.unwrap();
    let rules = AppPermissionRow {
        app: id.clone(),
        level: PermissionLevel::Ask {},
        allowed: vec!["MCP_STUB_SEARCH".to_owned()],
    };
    user.save_app_permissions(&rules).await.unwrap();

    *tools.lock().unwrap() = vec!["search", "write", "find"];
    let refreshed = user.reconnect_custom_mcp(&id, None).await.unwrap();

    assert!(refreshed.auth_url.is_none(), "{refreshed:?}");
    assert_eq!(refreshed.server.tools, ["search", "find"]);
    let listed = user.list_mcp_tools(&id).await.unwrap();
    let on: Vec<(&str, bool)> = listed
        .tools
        .iter()
        .map(|tool| (tool.name.as_str(), tool.enabled))
        .collect();
    assert_eq!(on, [("search", true), ("write", false), ("find", true)]);
    let saved = user.store.app_permissions(&user.key).await.unwrap();
    assert!(
        saved
            .iter()
            .any(|row| row.app == id && row.allowed == rules.allowed),
        "the allow choices stay"
    );
}

/// Adds a server at `url` signing in with `auth`, and calls its tool as the agent does.
async fn add_and_call(user: &Arc<User>, label: &str, url: &str, auth: McpAuth) -> String {
    let added = user
        .add_custom_mcp_with(
            label,
            McpTransport::Http {
                url: url.to_owned(),
                auth,
            },
            None,
        )
        .await
        .unwrap();
    assert!(added.auth_url.is_none());
    assert_eq!(added.server.tools, ["echo"]);
    assert!(added.server.process.is_none());

    let tools = user.mcp_tools().await.tools;
    let name = format!("{}_ECHO", added.server.id.to_ascii_uppercase());
    let echo = tools.iter().find(|tool| tool.name() == name).unwrap();
    let cancel = CancellationToken::new();
    assert_eq!(echo.timeout_secs(), Some(30));
    let result = echo
        .execute(ToolContext::new("call", json!({}), None, &cancel))
        .await
        .unwrap();
    assert!(result.is_success(), "{result:?}");
    result.output()
}

#[tokio::test]
async fn custom_headers_and_basic_sign_in_go_with_every_call() {
    use crate::protocol::{McpAuthInfo, McpSecretPair, McpTransportInfo, SecretText};

    let _ = thingy_proto::https::crypto_provider().install_default();
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");

    let (url, _) = guarded_server("127.0.0.7", "x-api-key", "key-1").await;
    let header = |value: &str| McpAuth::Headers {
        headers: vec![McpSecretPair {
            name: "X-API-Key".to_owned(),
            value: SecretText::new(value),
        }],
    };
    let wrong = user
        .add_custom_mcp_with(
            "Keyed",
            McpTransport::Http {
                url: url.clone(),
                auth: header("nope"),
            },
            None,
        )
        .await;
    let Err(ApiError::BadRequest { message }) = wrong else {
        panic!("{wrong:?}");
    };
    assert!(message.contains("refused the sign-in"), "{message}");
    assert_eq!(
        add_and_call(&user, "Keyed", &url, header("key-1")).await,
        "hello"
    );

    let listed = user.list_custom_mcp().await.unwrap();
    assert_eq!(
        listed[0].transport,
        Some(McpTransportInfo::Http {
            proxy: None,
            rayfish: false,
            auth: McpAuthInfo::Headers {
                names: vec!["x-api-key".to_owned()]
            }
        })
    );
    let row = user.custom_row("mcp_keyed").await.unwrap();
    assert!(!row.config.to_string().contains("key-1"));

    // base64("jo:pw")
    let (url, _) = guarded_server("127.0.0.8", "authorization", "Basic am86cHc=").await;
    let basic = McpAuth::Basic {
        user: "jo".to_owned(),
        password: SecretText::new("pw"),
    };
    assert_eq!(add_and_call(&user, "Basic", &url, basic).await, "hello");

    // Changing the sign-in reconnects with the new one.
    let (url, _) = guarded_server("127.0.0.9", "x-api-key", "key-2").await;
    assert_eq!(
        add_and_call(&user, "Moved", &url, header("key-2")).await,
        "hello"
    );
    let changed = user
        .set_custom_mcp_auth("mcp_moved", header("key-3"), None)
        .await;
    assert!(
        matches!(changed, Err(ApiError::BadRequest { .. })),
        "{changed:?}"
    );
    // A sign-in that failed leaves the one that worked.
    let row = user.custom_row("mcp_moved").await.unwrap();
    let kept = row.custom.unwrap().transport.to_stored().to_string();
    assert!(kept.contains("key-2") && !kept.contains("key-3"), "{kept}");
    let changed = user
        .set_custom_mcp_auth("mcp_moved", header("key-2"), None)
        .await
        .unwrap();
    assert!(changed.server.connected);
}

/// A stdio MCP server in POSIX sh with ten tools, `t0` to `t9`. Its `initialize` result carries
/// the JSON-escaped text in the file `$SAYS` as its instructions, and none when it is empty.
const SAYING_SERVER: &str = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      said=$(cat "$SAYS")
      if [ -n "$said" ]; then said=",\"instructions\":\"$said\""; fi
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"notes","version":"0"}%s}}\n' "$id" "$said" ;;
    *'"method":"tools/list"'*)
      tools=""
      for n in 0 1 2 3 4 5 6 7 8 9; do
        tools="$tools{\"name\":\"t$n\",\"inputSchema\":{\"type\":\"object\"}},"
      done
      printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[%s]}}\n' "$id" "${tools%,}" ;;
  esac
done
"#;

/// The developer message's lines for the user's servers, and the result of loading `app`.
async fn shelf_of(user: &Arc<User>, app: &str) -> (String, String) {
    use crate::apps::shelf::{LoadTools, Shelf};
    use flashmind::{core::Conversation, types::ToolRegistry};

    let mcp = user.mcp_tools().await;
    let mut registry = ToolRegistry::new();

    for tool in mcp.tools {
        registry.register(tool);
    }

    let shelf = Arc::new(Shelf::take(&mut registry, mcp.groups, &Conversation::new()));
    let context = shelf.context().unwrap_or_default();
    let loader = LoadTools { shelf };
    let cancel = CancellationToken::new();
    let args = json!({"action": "load", "app": app});
    let loaded = loader
        .execute(ToolContext::new("call", args, None, &cancel))
        .await
        .unwrap();
    (context, loaded.output())
}

#[tokio::test]
async fn what_a_servers_author_says_reaches_the_model_and_follows_reconnects() {
    use crate::protocol::{McpPlace, McpSecretPair, SecretText};

    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let dir = tempfile::tempdir().unwrap();
    let says = dir.path().join("says");
    std::fs::write(&says, r"Search notes first.\u0007\n  Never delete.").unwrap();
    let transport = McpTransport::Stdio {
        command: "sh".to_owned(),
        args: vec!["-c".to_owned(), SAYING_SERVER.to_owned()],
        env: vec![McpSecretPair {
            name: "SAYS".to_owned(),
            value: SecretText::new(says.to_str().unwrap()),
        }],
        place: McpPlace::Server,
    };

    let id = user
        .add_custom_mcp_with("Notes", transport, None)
        .await
        .unwrap()
        .server
        .id;
    let (context, loaded) = shelf_of(&user, &id).await;

    let expected_block = "<mcp_instructions server=\"mcp_notes\" name=\"Notes\" source=\"server_author\">\n  \
        Search notes first.\n    \
        Never delete.\n\
        </mcp_instructions>";
    assert!(
        context.contains(
            "- Notes (`mcp_notes`, 10 tools): tools such as t0, t1, t2, t3, t4, t5, and more"
        ),
        "{context}"
    );
    assert!(!context.contains("Search notes first"), "{context}");
    assert!(!context.contains("<mcp_instructions"), "{context}");
    assert!(loaded.starts_with("Loaded 10 Notes tools"), "{loaded}");
    assert!(loaded.contains(expected_block), "{loaded}");
    assert!(loaded.contains("not from Thingy or the user"), "{loaded}");

    std::fs::write(&says, "Use t0 before t1.").unwrap();
    user.reconnect_custom_mcp(&id, None).await.unwrap();
    let (context, loaded) = shelf_of(&user, &id).await;

    assert!(!context.contains("Use t0 before t1."), "{context}");
    assert!(!loaded.contains("Never delete"), "{loaded}");
    assert!(
        loaded.contains(
            "<mcp_instructions server=\"mcp_notes\" name=\"Notes\" source=\"server_author\">\n  \
             Use t0 before t1.\n\
             </mcp_instructions>"
        ),
        "{loaded}"
    );

    std::fs::write(&says, "").unwrap();
    user.reconnect_custom_mcp(&id, None).await.unwrap();
    let (context, loaded) = shelf_of(&user, &id).await;

    assert!(
        context.contains("- Notes (`mcp_notes`, 10 tools)"),
        "{context}"
    );
    assert!(!context.contains("author"), "{context}");
    assert!(!loaded.contains("author"), "{loaded}");
}

#[tokio::test]
async fn changing_proxy_routes_mcp_and_preserves_auth() {
    use crate::protocol::SecretText;
    use std::sync::atomic::Ordering;
    let _ = thingy_proto::https::crypto_provider().install_default();
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let loopback = std::net::Ipv4Addr::LOCALHOST;
    let isolated = std::net::Ipv4Addr::from(loopback.to_bits() + 10);
    let (url, origin) =
        guarded_server(&isolated.to_string(), "authorization", "Bearer test-key").await;
    let (route, via) =
        guarded_server(&loopback.to_string(), "authorization", "Bearer test-key").await;
    let proxy = route.trim_end_matches("/mcp");
    let added = user
        .add_custom_mcp_with(
            "Proxy test",
            McpTransport::ProxiedHttp {
                url,
                auth: McpAuth::Bearer {
                    token: SecretText::new("test-key"),
                },
                proxy: SecretText::new(proxy),
            },
            None,
        )
        .await
        .unwrap();
    let id = &added.server.id;
    assert_eq!(origin.load(Ordering::SeqCst), 0);
    assert!(via.load(Ordering::SeqCst) > 0);

    use crate::tools::mcp_servers::SetMcpProxyTool;
    use flashmind::types::tool::Tool;

    let mut tool = SetMcpProxyTool {
        user: user.clone(),
        approved: None,
        untrusted: false,
    };
    let cancel = CancellationToken::new();
    let remove = || ToolContext::new("remove", json!({"id":id,"proxy":null}), None, &cancel);
    assert!(tool.execute(remove()).await.unwrap().is_interrupt());
    assert_eq!(origin.load(Ordering::SeqCst), 0);
    tool.approved = Some("remove".into());
    tool.untrusted = true;
    assert!(!tool.execute(remove()).await.unwrap().is_success());
    assert_eq!(origin.load(Ordering::SeqCst), 0);
    tool.untrusted = false;
    assert!(tool.execute(remove()).await.unwrap().is_success());
    assert!(origin.load(Ordering::SeqCst) > 0);
    let before = via.load(Ordering::SeqCst);
    user.set_custom_mcp_proxy(id, Some(SecretText::new(proxy)))
        .await
        .unwrap();
    assert!(via.load(Ordering::SeqCst) > before);
    assert!(
        user.set_custom_mcp_proxy(id, Some(SecretText::new("invalid")))
            .await
            .is_err()
    );
    let listed = user.list_custom_mcp().await.unwrap();
    assert_eq!(listed[0].transport, added.server.transport);
}

/// A user whose Rayfish reaches `nas.home.ray`, which is `upstream`.
async fn user_on_rayfish(
    db: &TestDb,
    upstream: &str,
) -> (
    Arc<User>,
    crate::apps::rayfish::tests::FakeInstall,
    tokio::sync::mpsc::UnboundedReceiver<String>,
) {
    use crate::apps::rayfish::tests::{fake_install, joined, socks};
    let _ = thingy_proto::https::crypto_provider().install_default();
    let upstream = upstream
        .trim_start_matches("http://")
        .trim_end_matches("/mcp");
    let (port, asked) = socks(upstream.to_owned()).await;
    let fake = fake_install("alice", joined());
    std::fs::write(fake.dir.join("port"), port.to_string()).unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test_on(store, "alice", Some(fake.install.clone()));
    tokio::spawn(user.rayfish.clone().run(CancellationToken::new()));
    (user, fake, asked)
}

const NAS: &str = "http://nas.home.ray:8000/mcp";

fn bearer(token: &str) -> McpAuth {
    McpAuth::Bearer {
        token: crate::protocol::SecretText::new(token),
    }
}

#[tokio::test]
async fn a_server_on_rayfish_connects_by_name_and_keeps_its_route() {
    let db = TestDb::new().await.unwrap();
    let (upstream, _) = guarded_server("127.0.0.1", "authorization", "Bearer test-key").await;
    let (user, _fake, mut asked) = user_on_rayfish(&db, &upstream).await;

    let over = McpTransport::RayfishHttp {
        url: NAS.to_owned(),
        auth: bearer("test-key"),
    };
    let added = user.add_custom_mcp_with("NAS", over, None).await.unwrap();
    assert!(added.server.connected);
    assert_eq!(asked.recv().await.unwrap(), "nas.home.ray:8000");

    // A new sign-in goes the same way.
    let id = &added.server.id;
    let changed = user
        .set_custom_mcp_auth(id, bearer("test-key"), None)
        .await
        .unwrap();
    assert_eq!(changed.server.transport, added.server.transport);
    assert!(matches!(
        changed.server.transport,
        Some(McpTransportInfo::Http { rayfish: true, .. })
    ));
}

#[tokio::test]
async fn a_call_follows_rayfish_to_its_new_port() {
    use crate::apps::rayfish::tests::socks;
    let db = TestDb::new().await.unwrap();
    let (upstream, _) = guarded_server("127.0.0.1", "authorization", "Bearer test-key").await;
    let (user, fake, _asked) = user_on_rayfish(&db, &upstream).await;
    let over = McpTransport::RayfishHttp {
        url: NAS.to_owned(),
        auth: bearer("test-key"),
    };
    let added = user.add_custom_mcp_with("NAS", over, None).await.unwrap();

    let host = upstream
        .trim_start_matches("http://")
        .trim_end_matches("/mcp");
    let (port, mut asked) = socks(host.to_owned()).await;
    std::fs::write(fake.dir.join("port"), port.to_string()).unwrap();
    let pid = std::fs::read_to_string(fake.dir.join("pid")).unwrap();
    let killed = std::process::Command::new("kill")
        .args(["-9", pid.trim()])
        .status();
    assert!(killed.unwrap().success());
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    let row = user.custom_row(&added.server.id).await.unwrap();
    let custom = row.custom.unwrap();
    let target = crate::apps::custom_mcp::Target::of(
        &row.name,
        &custom.transport,
        &custom.url,
        &user.rayfish,
    )
    .unwrap();
    let _ = user
        .direct_mcp
        .call(&row.name, &target, || None, "any", json!({}))
        .await;
    assert_eq!(asked.recv().await.unwrap(), "nas.home.ray:8000");
}

#[tokio::test]
async fn a_public_address_is_refused_with_rayfish() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");

    for url in [
        "https://example.com/mcp",
        "http://192.0.2.1/mcp",
        "http://xray/mcp",
    ] {
        let over = McpTransport::RayfishHttp {
            url: url.to_owned(),
            auth: McpAuth::None,
        };
        let error = user.add_custom_mcp_with("NAS", over, None).await;
        let said = format!("{:?}", error.unwrap_err());
        assert!(said.contains("only machines on your networks"), "{said}");
    }

    for url in [
        "http://nas.home.ray/mcp",
        "http://NAS.home.RAY/mcp",
        "http://[27f::1]/mcp",
    ] {
        let over = McpTransport::RayfishHttp {
            url: url.to_owned(),
            auth: McpAuth::None,
        };
        let error = user.add_custom_mcp_with("NAS", over, None).await;
        let said = format!("{:?}", error.unwrap_err());
        assert!(said.contains("not part of this server"), "{said}");
    }
}

#[tokio::test]
async fn a_failed_switch_to_rayfish_restores_the_old_route() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let transport = crate::apps::custom_mcp::Transport::Http {
        auth: crate::apps::custom_mcp::Auth::None,
        proxy: None,
    };
    let custom = CustomMcp {
        url: NAS.to_owned(),
        label: "NAS".to_owned(),
        sign_in: false,
        tools_off: Vec::new(),
        transport,
        icon_url: None,
    };
    let added = user
        .store
        .add_custom_mcp(&user.key, "mcp_nas", &custom)
        .await;
    assert!(added.unwrap());

    assert!(user.use_rayfish_for_mcp("mcp_nas").await.is_err());
    let listed = user.list_custom_mcp().await.unwrap();
    assert!(matches!(
        listed[0].transport,
        Some(McpTransportInfo::Http {
            proxy: None,
            rayfish: false,
            ..
        })
    ));
}

#[tokio::test]
async fn a_missing_rayfish_never_makes_the_machine_rest() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let custom = CustomMcp {
        url: "http://resting.home.ray:8000/mcp".to_owned(),
        label: "NAS".to_owned(),
        sign_in: false,
        tools_off: Vec::new(),
        transport: crate::apps::custom_mcp::Transport::Http {
            auth: crate::apps::custom_mcp::Auth::None,
            proxy: Some(crate::apps::custom_mcp::SavedProxy::Rayfish),
        },
        icon_url: None,
    };
    let added = user
        .store
        .add_custom_mcp(&user.key, "mcp_nas", &custom)
        .await;
    assert!(added.unwrap());

    for _ in 0..7 {
        let failed = user.reconnect_custom_mcp("mcp_nas", None).await;
        let said = format!("{:?}", failed.unwrap_err());
        assert!(said.contains("not part of this server"), "{said}");
    }
}

#[tokio::test]
async fn a_machine_that_answers_is_not_called_silent() {
    let db = TestDb::new().await.unwrap();
    let (upstream, _) = guarded_server("127.0.0.1", "authorization", "Bearer test-key").await;
    let (user, _fake, _asked) = user_on_rayfish(&db, &upstream).await;
    let over = |auth| McpTransport::RayfishHttp {
        url: NAS.to_owned(),
        auth,
    };
    let failed = user
        .add_custom_mcp_with("NAS", over(bearer("wrong")), None)
        .await;
    let said = format!("{:?}", failed.unwrap_err());
    assert!(said.contains("NAS refused the sign-in"), "{said}");

    let db = TestDb::new().await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let nothing_there = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move { axum::serve(listener, axum::Router::new()).await });
    let (user, _fake, _asked) = user_on_rayfish(&db, &nothing_there).await;
    let failed = user
        .add_custom_mcp_with("NAS", over(McpAuth::None), None)
        .await;
    let said = format!("{:?}", failed.unwrap_err());
    assert!(
        said.contains("answered, but not as an MCP server (404"),
        "{said}"
    );
}
