use super::*;
use crate::{apps::permissions::lookup, store::TestDb};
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
async fn an_allowed_mac_server_says_the_mac_is_not_linked_and_keeps_nothing() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let tool = AddMcpServerTool {
        user: user.clone(),
        approved: Some("call-1".to_owned()),
        untrusted: false,
    };
    let args = json!({"name": "Files", "command": "npx", "args": ["-y", "pkg"]});

    let result = run(&tool, "call-1", args).await;
    assert!(text(&result).contains("not linked"), "{}", text(&result));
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
    for tool in [ADD, REMOVE, LIST, SET_PROXY] {
        assert!(lookup(tool).is_none(), "{tool} is under the rules");
    }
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
