use super::*;
use flashmind::tools::mcp::McpToolAnnotations;

fn defs(names: &[&str]) -> Vec<McpToolDef> {
    names
        .iter()
        .map(|name| McpToolDef {
            name: (*name).to_owned(),
            description: None,
            input_schema: json!({"type": "object"}),
            annotations: McpToolAnnotations::default(),
        })
        .collect()
}

#[test]
fn a_clashing_name_is_not_usable() {
    let defs = defs(&["get-item", "get_item", "other"]);
    let usable: Vec<bool> = tool_list("mcp_notes", &defs, None)
        .tools
        .iter()
        .map(|tool| tool.usable)
        .collect();
    assert_eq!(usable, [true, false, true]);
}

#[test]
fn only_public_addresses_pass() {
    for ip in [
        "127.0.0.1",
        "10.1.2.3",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "::1",
        "fe80::1",
        "fd00::1",
        "::ffff:127.0.0.1",
        "200:1234::1",
        "2001:db8::1",
        "2002:7f00:1::1",
    ] {
        assert!(!is_public(ip.parse().unwrap()), "{ip} passed");
    }
    for ip in ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111"] {
        assert!(is_public(ip.parse().unwrap()), "{ip} refused");
    }
}

#[tokio::test]
async fn urls_must_be_https_without_credentials() {
    assert_eq!(
        check_url("http://example.com/mcp").await,
        Err(UrlError::NotHttps)
    );
    assert_eq!(check_url("example.com/mcp").await, Err(UrlError::NotHttps));
    assert_eq!(
        check_url("https://user:pw@example.com/mcp").await,
        Err(UrlError::Credentials)
    );
    assert_eq!(
        check_url("https://127.0.0.1/mcp").await,
        Err(UrlError::Private)
    );
    assert_eq!(
        check_url("https://[::1]:8443/mcp").await,
        Err(UrlError::Private)
    );
    assert_eq!(
        check_url("https://localhost/mcp").await,
        Err(UrlError::Private)
    );
}

#[test]
fn a_host_takes_a_few_calls_a_second_from_everyone() {
    let limits = Limits::default();
    let now = Instant::now();
    let mut permits = Vec::new();

    for i in 0..HOST_CALLS_PER_SECOND {
        permits.push(
            limits
                .begin_at("mcp.example", &format!("user{i}"), now)
                .unwrap(),
        );
    }

    assert_eq!(
        limits.begin_at("mcp.example", "other", now).err(),
        Some(Refused::HostBusy)
    );
    // Another host has its own budget.
    assert!(limits.begin_at("other.example", "other", now).is_ok());
    drop(permits);
    let later = now + Duration::from_secs(1);
    assert!(limits.begin_at("mcp.example", "other", later).is_ok());
}

#[test]
fn one_user_gets_a_few_calls_a_minute() {
    let limits = Limits::default();
    let start = Instant::now();

    for i in 0..USER_CALLS_PER_MINUTE {
        // Spread out so the host's per-second budget is not what stops it.
        let at = start + Duration::from_secs(u64::from(i));
        limits.begin_at("mcp.example", "alice", at).unwrap();
    }

    let at = start + Duration::from_secs(30);
    assert_eq!(
        limits.begin_at("mcp.example", "alice", at).err(),
        Some(Refused::UserLimit)
    );
    assert!(limits.begin_at("mcp.example", "bob", at).is_ok());
    let next_minute = start + Duration::from_secs(61);
    assert!(limits.begin_at("mcp.example", "alice", next_minute).is_ok());
}

#[test]
fn only_a_tools_annotations_make_it_a_read_or_a_destroyer() {
    const READS: Option<ServerHint> = Some(ServerHint::ReadOnly);
    const DESTROYS: Option<ServerHint> = Some(ServerHint::Destructive);
    // The tool's name, its readOnlyHint and destructiveHint, and what Thingy takes from them.
    let cases = [
        ("search_pages", Some(true), None, READS),
        ("search_pages", Some(true), Some(false), READS),
        ("delete_page", None, Some(true), DESTROYS),
        ("delete_page", Some(false), Some(true), DESTROYS),
        // A tool said to do both is not trusted to only read.
        ("purge", Some(true), Some(true), DESTROYS),
        ("create_page", Some(false), Some(false), None),
        ("create_page", None, Some(false), None),
        // A name that sounds like a read is not one.
        ("get_page", None, None, None),
        ("list_pages", Some(false), None, None),
    ];

    for (name, read_only_hint, destructive_hint, expected) in cases {
        let def = McpToolDef {
            name: name.to_owned(),
            description: None,
            input_schema: json!({"type": "object"}),
            annotations: McpToolAnnotations {
                read_only_hint,
                destructive_hint,
                // These say nothing of whether the tool writes.
                title: Some("Search pages".to_owned()),
                idempotent_hint: Some(true),
                open_world_hint: Some(false),
            },
        };
        assert_eq!(
            hint_of(&def),
            expected,
            "{name} read_only={read_only_hint:?} destructive={destructive_hint:?}"
        );
    }
}
