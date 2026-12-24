use super::*;
use crate::apps::permissions::ServerHint;
use flashmind::tools::mcp::McpToolAnnotations;
use serde_json::json;

#[test]
fn telegram_names_and_offsets_are_one_indexed() {
    assert!(!is_telegram("telegram"));
    assert!(!is_telegram("telegram-0"));
    assert!(!is_telegram("telegram-abc"));
    assert!(!is_telegram("fastmail-1"));

    assert!(is_telegram("telegram-1"));
    assert!(is_telegram("telegram-2"));
    assert_eq!(telegram_offset("telegram-1"), Some(1));
    assert_eq!(telegram_offset("telegram-12"), Some(12));
    assert_eq!(telegram_name(1), "telegram-1");
    assert_eq!(telegram_name(3), "telegram-3");
}

#[test]
fn target_runs_tgcli_mcp_human_with_store_dir() {
    let dir = Path::new("/data/workspace/telegram2");
    let Target::Stdio(stdio) = target(dir) else {
        panic!("expected stdio target");
    };
    assert_eq!(stdio.place, McpPlace::Server);
    assert_eq!(
        stdio.args,
        vec!["--store", "/data/workspace/telegram2", "--human"]
    );
    assert!(stdio.env.is_empty());
}

#[test]
fn pick_account_defaults_to_first_and_matches_label_or_name() {
    let accounts = vec![
        TelegramAccount {
            name: "telegram-1".to_owned(),
            offset: 1,
            store_dir: PathBuf::from("/data/workspace/telegram1"),
            label: Some("Alice (+15550001111)".to_owned()),
        },
        TelegramAccount {
            name: "telegram-2".to_owned(),
            offset: 2,
            store_dir: PathBuf::from("/data/workspace/telegram2"),
            label: Some("Work (+15550002222)".to_owned()),
        },
    ];

    assert_eq!(pick_account(&accounts, None).unwrap().name, "telegram-1");
    assert_eq!(
        pick_account(&accounts, Some("Work (+15550002222)"))
            .unwrap()
            .name,
        "telegram-2"
    );
    assert_eq!(
        pick_account(&accounts, Some("telegram-2")).unwrap().name,
        "telegram-2"
    );
    assert!(pick_account(&accounts, Some("unknown")).is_err());
}

#[test]
fn telegram_tools_hide_login_tools_preserve_hints_and_add_account_arg_when_multi() {
    let direct = Arc::new(Direct::default());
    let defs = vec![
        McpToolDef {
            name: "auth_start".to_owned(),
            description: Some("start login".to_owned()),
            input_schema: json!({"type": "object", "properties": {}}),
            annotations: McpToolAnnotations::default(),
        },
        McpToolDef {
            name: "chats_list".to_owned(),
            description: Some("List chats".to_owned()),
            input_schema: json!({"type": "object", "properties": {}}),
            annotations: McpToolAnnotations {
                read_only_hint: Some(true),
                ..Default::default()
            },
        },
        McpToolDef {
            name: "send".to_owned(),
            description: Some("Send a message".to_owned()),
            input_schema: json!({"type": "object", "properties": {"to": {"type": "string"}}}),
            annotations: McpToolAnnotations {
                destructive_hint: Some(true),
                ..Default::default()
            },
        },
    ];

    let one = vec![TelegramAccount {
        name: "telegram-1".to_owned(),
        offset: 1,
        store_dir: PathBuf::from("/data/workspace/telegram1"),
        label: Some("Alice (+15550001111)".to_owned()),
    }];
    let (tools, hints) = telegram_tools(&direct, &one, &defs);
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0].name(), "TELEGRAM_CHATS_LIST");
    assert_eq!(tools[1].name(), "TELEGRAM_SEND");
    assert_eq!(
        hints.get(&ToolSlug::new("TELEGRAM_CHATS_LIST")),
        Some(&ServerHint::ReadOnly)
    );
    assert_eq!(
        hints.get(&ToolSlug::new("TELEGRAM_SEND")),
        Some(&ServerHint::Destructive)
    );
    assert!(tools[0].parameters()["properties"].get("account").is_none());

    let two = vec![
        one[0].clone(),
        TelegramAccount {
            name: "telegram-2".to_owned(),
            offset: 2,
            store_dir: PathBuf::from("/data/workspace/telegram2"),
            label: Some("Work (+15550002222)".to_owned()),
        },
    ];
    let (tools_multi, _) = telegram_tools(&direct, &two, &defs);
    let account_enum = &tools_multi[1].parameters()["properties"]["account"]["enum"];
    assert_eq!(
        account_enum,
        &json!(["Alice (+15550001111)", "Work (+15550002222)"])
    );
}

#[test]
fn format_label_combines_user_and_phone() {
    assert_eq!(
        format_label(Some("Alice"), Some("+15550001111")).as_deref(),
        Some("Alice (+15550001111)")
    );
    assert_eq!(format_label(Some("Alice"), None).as_deref(), Some("Alice"));
    assert_eq!(
        format_label(None, Some("+15550001111")).as_deref(),
        Some("+15550001111")
    );
    assert_eq!(format_label(None, None), None);
}

#[test]
fn release_platform_maps_linux_and_macos() {
    let (os, arch) = release_platform().expect("supported test platform");
    assert!(matches!(os, "linux" | "darwin"));
    assert!(matches!(arch, "amd64" | "arm64"));
}
