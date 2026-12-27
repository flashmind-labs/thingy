use super::*;
use crate::{
    account::user::UserKey,
    apps::permissions::lookup,
    store::{CustomMcp, TestDb},
};
use flashmind::core::CancellationToken;

async fn run(tool: &dyn Tool, call: &str, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new(call, args, None, &cancel))
        .await
        .expect("tool runs")
}

fn text(result: &ToolResult) -> String {
    result
        .content()
        .iter()
        .filter_map(|part| match part {
            flashmind::types::ContentPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn headers_args() -> Value {
    json!({
        "name": "Notes",
        "url": "https://mcp.example.com/mcp",
        "auth": "headers",
        "headers": {"X-API-Key": "very-secret"}
    })
}

#[tokio::test]
async fn adding_asks_first_and_the_card_holds_no_secret() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let tool = AddMcpServerTool {
        user: user.clone(),
        approved: None,
        untrusted: false,
    };

    let result = run(&tool, "call-1", headers_args()).await;
    assert!(result.is_interrupt());
    assert!(user.list_custom_mcp().await.unwrap().is_empty());

    let args: AddArgs = serde_json::from_value(headers_args()).unwrap();
    let (checked, given) = Transport::from_request(args.transport().unwrap()).unwrap();
    let card = add_card("Notes", &checked, &given);
    let shown = serde_json::to_string(&card.fields).unwrap();
    assert_eq!(card.action, ADD_ACTION);
    assert!(card.action.starts_with("install "));
    assert!(shown.contains("x-api-key") || shown.contains("X-API-Key"));
    assert!(!shown.contains("very-secret"));
}

#[tokio::test]
async fn a_turn_on_untrusted_text_never_adds_or_removes() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    // Even a call that looks allowed is refused.
    let add = AddMcpServerTool {
        user: user.clone(),
        approved: Some("call-1".to_owned()),
        untrusted: true,
    };
    let result = run(&add, "call-1", headers_args()).await;
    assert!(!result.is_interrupt());
    assert!(text(&result).contains("cannot add or remove"));

    let remove = RemoveMcpServerTool {
        user: user.clone(),
        approved: Some("call-2".to_owned()),
        untrusted: true,
    };
    let result = run(&remove, "call-2", json!({"id": "mcp_notes"})).await;
    assert!(text(&result).contains("cannot add or remove"));
    assert!(user.list_custom_mcp().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_allowed_server_run_server_is_added_with_its_tools_listed() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let tool = AddMcpServerTool {
        user: user.clone(),
        approved: Some("call-1".to_owned()),
        untrusted: false,
    };
    let script = crate::apps::custom_mcp::direct::tests::FAKE_SERVER;
    let args = json!({
        "name": "Fake",
        "command": "sh",
        "args": ["-c", script],
        "env": {"GREETING": "there"},
        "runs_on": "server"
    });

    let result = run(&tool, "call-1", args).await;
    let said = text(&result);
    assert!(said.contains("MCP_FAKE_ECHO"), "{said}");

    let servers = user.list_custom_mcp().await.unwrap();
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0].process, Some(McpProcess::Running));
    assert!(matches!(
        &servers[0].transport,
        Some(McpTransportInfo::Stdio { env, place: McpPlace::Server, .. }) if env == &["GREETING"]
    ));

    let listed = run(&ListMcpServersTool { user: user.clone() }, "c", json!({})).await;
    assert!(text(&listed).contains("mcp_fake"));

    let remove = RemoveMcpServerTool {
        user: user.clone(),
        approved: None,
        untrusted: false,
    };
    assert!(
        run(&remove, "call-2", json!({"id": "mcp_fake"}))
            .await
            .is_interrupt()
    );
    let remove = RemoveMcpServerTool {
        user: user.clone(),
        approved: Some("call-2".to_owned()),
        untrusted: false,
    };
    assert!(text(&run(&remove, "call-2", json!({"id": "mcp_fake"})).await).contains("Removed"));
    assert!(user.list_custom_mcp().await.unwrap().is_empty());
}

/// Always must never cover adding or removing a server: these tools are
/// outside the rules.
#[test]
fn server_changes_are_not_under_the_rules() {
    for tool in NAMES {
        assert!(lookup(tool).is_none(), "{tool} is under the rules");
    }

    // An added server called "Set" with a tool "icon" still is.
    assert!(lookup("MCP_SET_ICON").is_some());
}

#[test]
fn proxy_arguments_and_approval_hide_credentials() {
    assert!(serde_json::from_value::<ProxyArgs>(json!({"id":"notes"})).is_err());
    assert!(serde_json::from_value::<ProxyArgs>(json!({"id":"notes","proxy":null})).is_ok());
    let mut args = headers_args();
    args["proxy"] = json!("socks5h://example:secret@proxy.example.com");
    let args: AddArgs = serde_json::from_value(args).unwrap();
    let (transport, given) = Transport::from_request(args.transport().unwrap()).unwrap();
    let restored = Transport::stored(Some(transport.to_stored()), None, false);
    assert!(!restored.via_registry());
    let card = add_card("Notes", &restored, &given);
    let shown = serde_json::to_string(&card.fields).unwrap();
    assert!(shown.contains("socks5h://proxy.example.com"));
    assert!(!shown.contains("secret"));
    assert!(!format!("{restored:?}").contains("secret"));
}

/// A user with the added server `mcp_notes`, whose icon is `icon_url`.
async fn user_with_notes(db: &TestDb, icon_url: Option<&str>) -> Arc<User> {
    let store = db.store().await.unwrap();
    let custom = CustomMcp {
        url: "https://notes.example.com/mcp".to_owned(),
        label: "Notes".to_owned(),
        sign_in: false,
        tools_off: Vec::new(),
        transport: Transport::Http {
            proxy: None,
            auth: crate::apps::custom_mcp::Auth::None,
        },
        icon_url: icon_url.map(str::to_owned),
    };
    assert!(
        store
            .add_custom_mcp(&UserKey::for_test("alice"), "mcp_notes", &custom)
            .await
            .unwrap()
    );
    User::for_test(store, "alice")
}

async fn icon_of(user: &User) -> Option<String> {
    let mut rows = user.mcp_servers().await.unwrap();
    rows.remove(0).custom.unwrap().icon_url
}

#[tokio::test]
async fn an_icon_is_refused_from_untrusted_text_or_with_bad_arguments() {
    let db = TestDb::new().await.unwrap();
    let user = user_with_notes(&db, None).await;
    let mut tool = SetMcpServerIconTool {
        user: user.clone(),
        untrusted: true,
    };
    let args = |id: &str, url: &str| json!({"id": id, "icon_url": url});

    let refused = run(&tool, "c", args("mcp_notes", "https://example.com/a.png")).await;
    assert!(text(&refused).contains("came in from outside"));

    tool.untrusted = false;
    let refused = run(&tool, "c", args("mcp_nope", "https://example.com/a.png")).await;
    assert!(text(&refused).contains("mcp_list"));
    let refused = run(&tool, "c", args("mcp_notes", "http://example.com/a.png")).await;
    assert!(text(&refused).contains("https://"));
    let refused = run(&tool, "c", args("mcp_notes", "https://127.0.0.1/a.png")).await;
    assert!(text(&refused).contains("did not load"));

    assert_eq!(icon_of(&user).await, None);
}

#[tokio::test]
async fn an_icon_that_shows_stays_unless_replaced() {
    let db = TestDb::new().await.unwrap();
    // One on the user's network counts as shown.
    let old = "https://192.168.1.10/icon.png";
    let user = user_with_notes(&db, Some(old)).await;
    let tool = SetMcpServerIconTool {
        user: user.clone(),
        untrusted: false,
    };
    let args = |replace: bool| json!({"id": "mcp_notes", "icon_url": "https://127.0.0.1/a.png", "replace": replace});

    assert!(text(&run(&tool, "c", args(false)).await).contains("already has an icon"));
    // Past that check, the new one is still checked.
    assert!(text(&run(&tool, "c", args(true)).await).contains("did not load"));
    assert_eq!(icon_of(&user).await.as_deref(), Some(old));
}

#[tokio::test]
async fn a_search_that_ends_late_keeps_the_chosen_icon() {
    let db = TestDb::new().await.unwrap();
    let user = user_with_notes(&db, None).await;
    let store = db.store().await.unwrap();
    let key = UserKey::for_test("alice");
    let chosen = "https://example.com/chosen.png";
    store.set_mcp_icon(&key, "mcp_notes", chosen).await.unwrap();
    store
        .set_found_mcp_icon(
            &key,
            "mcp_notes",
            "https://notes.example.com/mcp",
            "https://notes.example.com/favicon.ico",
        )
        .await
        .unwrap();

    assert_eq!(icon_of(&user).await.as_deref(), Some(chosen));
}

#[tokio::test]
#[ignore = "reaches the internet"]
async fn a_real_icon_is_set_and_the_list_says_when_one_is_missing() {
    let db = TestDb::new().await.unwrap();
    let user = user_with_notes(&db, None).await;
    let list = ListMcpServersTool { user: user.clone() };
    assert!(text(&run(&list, "c", json!({})).await).contains("no icon"));

    let tool = SetMcpServerIconTool {
        user: user.clone(),
        untrusted: false,
    };
    let page = json!({"id": "mcp_notes", "icon_url": "https://nextdns.io/"});
    assert!(text(&run(&tool, "c", page).await).contains("not an image"));

    let icon = "https://nextdns.io/favicon.ico";
    let result = run(&tool, "c", json!({"id": "mcp_notes", "icon_url": icon})).await;
    assert!(result.is_success(), "{}", text(&result));
    assert_eq!(icon_of(&user).await.as_deref(), Some(icon));
    assert!(!text(&run(&list, "c", json!({})).await).contains("no icon"));
}
