use super::{
    guard::{Check, check},
    records::*,
    *,
};
use crate::{
    account::user::User,
    protocol::PermissionLevel,
    store::{AppPermissionRow, ChatAllow, TestDb},
};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::Arc};

#[test]
fn a_chat_allow_runs_without_asking_but_never_past_read_only() {
    let mut rules = Rules::from(vec![AppPermissionRow {
        app: "notion".into(),
        level: PermissionLevel::ReadOnly {},
        allowed: Vec::new(),
    }]);
    let args = Value::Null;
    let gmail = lookup("GMAIL_SEND_EMAIL").unwrap().0;
    assert!(matches!(
        check(&rules, &gmail, "GMAIL_SEND_EMAIL", &args),
        Check::Ask(_)
    ));
    let allow = |app: &str, tool: &str| ChatAllow {
        app: app.into(),
        tool: tool.into(),
    };
    rules.allow_in_chat(vec![
        allow("gmail", "GMAIL_SEND_EMAIL"),
        allow("notion", "NOTION_CREATE_NOTION_PAGE"),
    ]);
    assert!(matches!(
        check(&rules, &gmail, "GMAIL_SEND_EMAIL", &args),
        Check::Run
    ));
    // Only the action allowed.
    assert!(matches!(
        check(&rules, &gmail, "GMAIL_MOVE_TO_TRASH", &args),
        Check::Ask(_)
    ));
    let notion = lookup("NOTION_CREATE_NOTION_PAGE").unwrap().0;
    assert!(matches!(
        check(&rules, &notion, "NOTION_CREATE_NOTION_PAGE", &args),
        Check::Refuse(_)
    ));
}

/// A tool that is only its name.
struct Named(&'static str);

#[async_trait]
impl Tool for Named {
    fn name(&self) -> &str {
        self.0
    }
    fn description(&self) -> &str {
        ""
    }
    fn parameters(&self) -> Value {
        json!({"type": "object"})
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        Ok(ToolResult::success(ctx.tool_call_id, ""))
    }
}

#[test]
fn an_untrusted_turn_keeps_only_read_tools() {
    let tools: Vec<Arc<dyn Tool>> = vec![
        Arc::new(Named("GMAIL_FETCH_EMAILS")),
        Arc::new(Named("GMAIL_SEND_EMAIL")),
        Arc::new(Named("FASTMAIL_UPDATE_EMAIL")),
        Arc::new(Named("MCP_MY-NOTES_SEARCH_PAGES")),
    ];
    let kept: Vec<String> = read_tools_only(tools, &HashSet::new())
        .iter()
        .map(|tool| tool.name().to_owned())
        .collect();
    assert_eq!(kept, ["GMAIL_FETCH_EMAILS"]);
    assert!(crate::routines::wake::Rule::Accounts.untrusted());
    assert!(crate::routines::wake::Rule::Digest.untrusted());
    assert!(crate::routines::wake::Rule::Triaged.untrusted());
    assert!(!crate::routines::wake::Rule::Place.untrusted());
}

/// Every tool the agent can get from a catalog app or Fastmail, and whether it writes.
/// A new tool has to be added here, so its class is a decision and not a default.
const READS: Acts = Acts::Never;
const WRITES: Acts = Acts::Always;
/// Mail tools that ask when they move mail and run when they only flag or label it.
const MOVING: Acts = Acts::WhenMoving;
const CLASSES: &[(&str, Acts)] = &[
    ("GMAIL_FETCH_EMAILS", READS),
    ("GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID", READS),
    ("GMAIL_GET_ATTACHMENT", READS),
    ("GMAIL_SEARCH_PEOPLE", READS),
    ("GMAIL_SEND_EMAIL", WRITES),
    ("GMAIL_REPLY_TO_THREAD", WRITES),
    ("GMAIL_MOVE_TO_TRASH", WRITES),
    ("GMAIL_BATCH_MODIFY_MESSAGES", MOVING),
    ("GOOGLECALENDAR_EVENTS_LIST_ALL_CALENDARS", READS),
    ("GOOGLECALENDAR_FREE_BUSY_QUERY", READS),
    ("GOOGLECALENDAR_CREATE_EVENT", WRITES),
    ("GOOGLECALENDAR_PATCH_EVENT", WRITES),
    ("GOOGLECALENDAR_DELETE_EVENT", WRITES),
    ("NOTION_SEARCH_NOTION_PAGE", READS),
    ("NOTION_GET_PAGE_MARKDOWN", READS),
    ("NOTION_QUERY_DATABASE", READS),
    ("NOTION_CREATE_NOTION_PAGE", WRITES),
    ("NOTION_ADD_MULTIPLE_PAGE_CONTENT", WRITES),
    ("NOTION_UPDATE_PAGE", WRITES),
    ("NOTION_INSERT_ROW_FROM_NL", WRITES),
    ("GOOGLEDRIVE_LIST_FILES", READS),
    ("GOOGLEDRIVE_GET_FILE_METADATA", READS),
    ("GOOGLEDRIVE_EXPORT_GOOGLE_WORKSPACE_FILE", READS),
    ("GOOGLEDRIVE_DOWNLOAD_FILE", READS),
    ("OUTLOOK_SEARCH_MESSAGES", READS),
    ("OUTLOOK_GET_MESSAGE", READS),
    ("OUTLOOK_DOWNLOAD_OUTLOOK_ATTACHMENT", READS),
    ("OUTLOOK_QUERY_EMAILS", READS),
    ("OUTLOOK_GET_CALENDAR_VIEW", READS),
    ("OUTLOOK_SEND_EMAIL", WRITES),
    ("OUTLOOK_REPLY_EMAIL", WRITES),
    ("OUTLOOK_UPDATE_EMAIL", WRITES),
    ("OUTLOOK_MOVE_MESSAGE", WRITES),
    ("OUTLOOK_BATCH_MOVE_MESSAGES", WRITES),
    ("OUTLOOK_CALENDAR_CREATE_EVENT", WRITES),
    ("OUTLOOK_ACCEPT_EVENT", WRITES),
    ("OUTLOOK_DECLINE_EVENT", WRITES),
    ("OUTLOOK_UPDATE_CALENDAR_EVENT", WRITES),
    ("OUTLOOK_DELETE_CALENDAR_EVENT", WRITES),
    ("MICROSOFT_TEAMS_SEARCH_MESSAGES", READS),
    ("MICROSOFT_TEAMS_CHATS_GET_ALL_CHATS", READS),
    ("MICROSOFT_TEAMS_GET_CHAT_MESSAGE", READS),
    ("MICROSOFT_TEAMS_TEAMS_LIST_CHANNEL_MESSAGES", READS),
    ("MICROSOFT_TEAMS_TEAMS_POST_CHAT_MESSAGE", WRITES),
    ("ONE_DRIVE_SEARCH_DRIVE_ITEMS", READS),
    ("ONE_DRIVE_GET_RECENT_ITEMS", READS),
    ("ONE_DRIVE_GET_SHARED_ITEMS", READS),
    ("ONE_DRIVE_GET_ITEM", READS),
    ("ONE_DRIVE_LIST_FOLDER_CHILDREN", READS),
    ("ONE_DRIVE_GET_DRIVE_ITEM_BY_SHARING_URL", READS),
    ("ONE_DRIVE_DOWNLOAD_FILE", READS),
    ("ONE_DRIVE_MOVE_ITEM", WRITES),
    ("ONE_DRIVE_ONEDRIVE_CREATE_FOLDER", WRITES),
    ("ONE_DRIVE_CREATE_LINK", WRITES),
    ("EXCEL_SEARCH_FILES", READS),
    ("EXCEL_GET_WORKSHEET_USED_RANGE", READS),
    ("EXCEL_LIST_TABLE_COLUMNS", READS),
    ("EXCEL_INSERT_RANGE", WRITES),
    ("SLACK_SEARCH_MESSAGES", READS),
    ("SLACK_FETCH_CONVERSATION_HISTORY", READS),
    ("SLACK_FETCH_MESSAGE_THREAD_FROM_A_CONVERSATION", READS),
    ("SLACK_LIST_UNREAD_CHANNEL_MESSAGES", READS),
    ("SLACK_FIND_CHANNELS", READS),
    ("SLACK_FIND_USERS", READS),
    // Only opens the channel a message needs; the send asks.
    ("SLACK_OPEN_DM", READS),
    ("SLACK_SEND_MESSAGE", WRITES),
    ("SLACK_ADD_REACTION_TO_AN_ITEM", WRITES),
    ("GITHUB_LIST_NOTIFICATIONS", READS),
    ("GITHUB_GET_A_THREAD", READS),
    ("GITHUB_SEARCH_ISSUES_AND_PULL_REQUESTS", READS),
    ("GITHUB_GET_AN_ISSUE", READS),
    ("GITHUB_GET_A_PULL_REQUEST", READS),
    ("GITHUB_LIST_ISSUE_COMMENTS", READS),
    ("GITHUB_LIST_REPOSITORIES_FOR_THE_AUTHENTICATED_USER", READS),
    ("GITHUB_MARK_A_THREAD_AS_READ", WRITES),
    ("GITHUB_MARK_A_THREAD_AS_DONE", WRITES),
    ("GITHUB_CREATE_AN_ISSUE", WRITES),
    ("GITHUB_CREATE_AN_ISSUE_COMMENT", WRITES),
    ("GITHUB_UPDATE_AN_ISSUE", WRITES),
    ("FASTMAIL_SEARCH_EMAIL", READS),
    ("FASTMAIL_READ_EMAIL", READS),
    ("FASTMAIL_READ_THREAD", READS),
    ("FASTMAIL_READ_ATTACHMENT", READS),
    ("FASTMAIL_LIST_FOLDERS", READS),
    ("FASTMAIL_LIST_IDENTITIES", READS),
    ("FASTMAIL_LIST_CALENDARS", READS),
    ("FASTMAIL_SEARCH_EVENTS", READS),
    ("FASTMAIL_SEARCH_CONTACTS", READS),
    // A draft stays in the user's mailbox and an upload only stages a file for one.
    ("FASTMAIL_DRAFT_EMAIL", READS),
    ("FASTMAIL_UPLOAD_ATTACHMENT", READS),
    ("FASTMAIL_SEND_EMAIL", WRITES),
    ("FASTMAIL_UPDATE_EMAIL", MOVING),
    ("FASTMAIL_ARCHIVE_EMAIL", WRITES),
    ("FASTMAIL_DELETE_EMAIL", WRITES),
    ("FASTMAIL_CREATE_EVENT", WRITES),
    ("FASTMAIL_UPDATE_EVENT", WRITES),
    ("FASTMAIL_DELETE_EVENT", WRITES),
    ("FASTMAIL_RSVP_EVENT", WRITES),
    ("FASTMAIL_CREATE_CONTACT", WRITES),
    ("FASTMAIL_UPDATE_CONTACT", WRITES),
    ("FASTMAIL_DELETE_CONTACT", WRITES),
];

/// Tools no table lists: of catalog apps, of Fastmail and of servers the user added.
const UNKNOWN: &[(&str, &str)] = &[
    ("GMAIL_DELETE_DRAFT", "gmail"),
    ("gmail_list_labels", "gmail"),
    ("GOOGLEDRIVE_DELETE_FILE", "googledrive"),
    ("ONE_DRIVE_DELETE_ITEM", "one_drive"),
    ("MICROSOFT_TEAMS_DELETE_CHAT", "microsoft_teams"),
    ("FASTMAIL_EMPTY_FOLDER", "fastmail"),
    ("MCP_NOTES_SEARCH_PAGES", "mcp_notes"),
    ("MCP_NOTES_DELETE_PAGE", "mcp_notes"),
];

/// Every slug the catalog and Fastmail give the agent.
fn every_tool() -> Vec<String> {
    let listed = CATALOG
        .iter()
        .flat_map(|app| app.tools.iter().map(|picked| picked.slug.to_owned()));
    let fastmail = FASTMAIL_TOOLS
        .iter()
        .map(|(name, _)| format!("FASTMAIL_{}", name.to_uppercase()));
    listed.chain(fastmail).collect()
}

/// What the guard does with one call of `tool` under `rules`: `None` when the turn does not get the tool.
async fn decide(tool: &'static str, rules: Rules, approved: Option<&str>) -> Option<&'static str> {
    decide_with(tool, json!({}), rules, approved).await
}

/// [`decide`] for a call with `args`.
async fn decide_with(
    tool: &'static str,
    args: Value,
    rules: Rules,
    approved: Option<&str>,
) -> Option<&'static str> {
    let token = tokio_util::sync::CancellationToken::new();
    let guarded = guard(
        vec![Arc::new(Named(tool))],
        rules,
        approved.map_or_else(Approved::default, |id| Approved::of(tool, id, args.clone())),
        &HashSet::new(),
        &ServerHints::new(),
        None,
        None,
    );
    let result = guarded
        .first()?
        .execute(ToolContext::new("call", args, None, &token))
        .await
        .unwrap();

    Some(if result.is_interrupt() {
        "asks"
    } else {
        "runs"
    })
}

fn level_of(app: &str, level: PermissionLevel, allowed: &[&str]) -> Rules {
    Rules::from(vec![AppPermissionRow {
        app: app.into(),
        level,
        allowed: allowed.iter().map(|&tool| tool.to_owned()).collect(),
    }])
}

#[test]
fn every_tool_has_a_pinned_class() {
    for &(tool, acts) in CLASSES {
        let found = lookup(tool).unwrap_or_else(|| panic!("{tool} has no app"));
        assert_eq!(found.1, acts, "{tool}");
        // Composio's wrappers lowercase the slug.
        assert_eq!(lookup(&tool.to_lowercase()).unwrap().1, acts, "{tool}");
    }

    let pinned: HashSet<&str> = CLASSES.iter().map(|(tool, _)| *tool).collect();
    assert_eq!(pinned.len(), CLASSES.len(), "a tool is pinned twice");

    for tool in every_tool() {
        assert!(pinned.contains(tool.as_str()), "{tool} is not in CLASSES");
    }

    assert_eq!(
        pinned.len(),
        every_tool().len(),
        "CLASSES names a tool no app has"
    );
}

#[tokio::test]
async fn by_default_reads_run_and_writes_ask() {
    // A call with no arguments moves nothing, so a tool that asks only on a move runs.
    for &(tool, acts) in CLASSES {
        let expected = if acts == WRITES { "asks" } else { "runs" };
        assert_eq!(
            decide(tool, Rules::default(), None).await,
            Some(expected),
            "{tool}"
        );
    }
}

#[tokio::test]
async fn an_unknown_tool_is_a_write() {
    for &(tool, app) in UNKNOWN {
        let (found, acts) = lookup(tool).unwrap_or_else(|| panic!("{tool} has no app"));
        assert_eq!((found.as_ref(), acts), (app, WRITES), "{tool}");
        assert_eq!(
            decide(tool, Rules::default(), None).await,
            Some("asks"),
            "{tool}"
        );
        assert!(read_tool_app(tool, &HashSet::new()).is_none(), "{tool}");
        assert!(
            read_tools_only(vec![Arc::new(Named(tool))], &HashSet::new()).is_empty(),
            "{tool}"
        );
        let approval = approval_for(&found, tool, &json!({}));
        assert!(approval.fields.is_empty(), "{tool}");
        // Read only takes it away.
        let read_only = level_of(app, PermissionLevel::ReadOnly {}, &[]);
        assert_eq!(decide(tool, read_only, None).await, None, "{tool}");
    }

    // Thingy's own tools are not an app's, and a name that only starts like one is not either.
    for tool in ["open_maps", "web_search", "GMAILER_SEND", "SLACK", "SLACK_"] {
        assert!(lookup(tool).is_none(), "{tool}");
        assert_eq!(
            decide(tool, Rules::default(), None).await,
            Some("runs"),
            "{tool}"
        );
    }
}

#[tokio::test]
async fn the_level_and_the_users_yes_decide_a_write() {
    /// One write under one set of rules.
    struct Case {
        name: &'static str,
        tool: &'static str,
        rules: Rules,
        /// The call the user just allowed once.
        approved: Option<&'static str>,
        expected: Option<&'static str>,
    }

    let ask = PermissionLevel::Ask {};
    let cases = [
        Case {
            name: "ask first",
            tool: "GMAIL_MOVE_TO_TRASH",
            rules: Rules::default(),
            approved: None,
            expected: Some("asks"),
        },
        Case {
            name: "allowed once",
            tool: "GMAIL_MOVE_TO_TRASH",
            rules: Rules::default(),
            approved: Some("call"),
            expected: Some("runs"),
        },
        Case {
            name: "another call allowed once",
            tool: "GMAIL_MOVE_TO_TRASH",
            rules: Rules::default(),
            approved: Some("other"),
            expected: Some("asks"),
        },
        Case {
            name: "always allowed",
            tool: "GMAIL_MOVE_TO_TRASH",
            rules: level_of("gmail", ask, &["GMAIL_MOVE_TO_TRASH"]),
            approved: None,
            expected: Some("runs"),
        },
        Case {
            name: "another action always allowed",
            tool: "GMAIL_SEND_EMAIL",
            rules: level_of("gmail", ask, &["GMAIL_MOVE_TO_TRASH"]),
            approved: None,
            expected: Some("asks"),
        },
        Case {
            name: "allow all",
            tool: "GMAIL_SEND_EMAIL",
            rules: level_of("gmail", PermissionLevel::Allow {}, &[]),
            approved: None,
            expected: Some("runs"),
        },
        Case {
            name: "another app allows all",
            tool: "GMAIL_SEND_EMAIL",
            rules: level_of("notion", PermissionLevel::Allow {}, &[]),
            approved: None,
            expected: Some("asks"),
        },
        Case {
            name: "read only",
            tool: "GMAIL_SEND_EMAIL",
            rules: level_of("gmail", PermissionLevel::ReadOnly {}, &[]),
            approved: None,
            expected: None,
        },
        Case {
            name: "read only keeps reads",
            tool: "GMAIL_FETCH_EMAILS",
            rules: level_of("gmail", PermissionLevel::ReadOnly {}, &[]),
            approved: None,
            expected: Some("runs"),
        },
        Case {
            name: "a custom server's tool always allowed",
            tool: "MCP_NOTES_DELETE_PAGE",
            rules: level_of("mcp_notes", ask, &["MCP_NOTES_DELETE_PAGE"]),
            approved: None,
            expected: Some("runs"),
        },
    ];

    for case in cases {
        assert_eq!(
            decide(case.tool, case.rules, case.approved).await,
            case.expected,
            "{}",
            case.name
        );
    }

    // "Allow in this chat" covers the one action, in the one app.
    let mut rules = Rules::default();
    rules.allow_in_chat(vec![ChatAllow {
        app: "fastmail".into(),
        tool: "FASTMAIL_DELETE_EMAIL".into(),
    }]);
    assert_eq!(
        decide("FASTMAIL_DELETE_EMAIL", rules.clone(), None).await,
        Some("runs")
    );
    assert_eq!(
        decide("FASTMAIL_SEND_EMAIL", rules, None).await,
        Some("asks")
    );
}

#[test]
fn a_card_carries_every_argument_with_secrets_masked() {
    let args = json!({
        "to": [{"name": "Jo", "email": "jo@example.com"}],
        "subject": "  Plans  ",
        "options": {"api_key": "sk-live-1", "retries": 3, "draft": false, "reply_to": null},
        "Authorization": "Bearer abc",
        "refreshToken": {"value": "r1"},
        "link": "https://files.example/a/b.pdf?X-Amz-Signature=s",
        "plain": "https://files.example/a/b.pdf",
    });
    let (app, _) = lookup("gmail_send_email").unwrap();
    let card = approval_for(&app, "gmail_send_email", &args);
    let shown: Value = serde_json::from_str(&card.arguments).unwrap();
    assert_eq!(
        shown,
        json!({
            "to": [{"name": "Jo", "email": "jo@example.com"}],
            "subject": "  Plans  ",
            "options": {"api_key": MASKED, "retries": 3, "draft": false, "reply_to": null},
            "Authorization": MASKED,
            "refreshToken": MASKED,
            "link": "files.example/…/b.pdf",
            "plain": "https://files.example/a/b.pdf",
        })
    );
    assert!(!card.arguments.contains("sk-live-1"));
    assert!(!card.arguments.contains("abc"));
    // The plain card above it is as before.
    assert_eq!(
        card.fields,
        call_fields(&app, "gmail_send_email", &args, &Default::default())
    );
    // A call with no arguments carries none.
    assert_eq!(shown_arguments(&json!({})), "");
    // A count of tokens shows; a file's base64 shows its start and how much more there is.
    let data = "A".repeat(MAX_ARGUMENT_CHARS + 10);
    let shown: Value = serde_json::from_str(&shown_arguments(
        &json!({"max_tokens": 50, "access_tokens": ["t"], "data": data}),
    ))
    .unwrap();
    assert_eq!(shown["max_tokens"], 50);
    assert_eq!(shown["access_tokens"], MASKED);
    assert_eq!(
        shown["data"],
        format!(
            "{}… (and 10 more characters)",
            "A".repeat(MAX_ARGUMENT_CHARS)
        )
    );
}

#[tokio::test]
async fn an_answer_runs_every_call_its_card_listed_and_no_other() {
    let token = tokio_util::sync::CancellationToken::new();
    let moves = |message: &str| json!({"message_id": message, "destination_id": "archive"});
    let approved = Approved::default();
    for id in ["a", "b"] {
        let call = ToolCall {
            id: id.to_owned(),
            name: "OUTLOOK_MOVE_MESSAGE".to_owned(),
            arguments: moves(id),
        };
        approved.add(call, AllowFor::Once, None);
    }
    let guarded = guard(
        vec![Arc::new(Named("OUTLOOK_MOVE_MESSAGE"))],
        Rules::default(),
        approved,
        &HashSet::new(),
        &ServerHints::new(),
        None,
        None,
    );
    let tool = guarded.first().unwrap();

    // Each runs once, with the arguments that the card had.
    for (id, message, asks) in [
        ("a", "other", true),
        ("a", "a", false),
        ("a", "a", true),
        ("b", "b", false),
        ("c", "c", true),
    ] {
        let args = moves(message);
        let result = tool
            .execute(ToolContext::new(id, args, None, &token))
            .await
            .unwrap();
        assert_eq!(result.is_interrupt(), asks, "{id}");
    }
}

#[tokio::test]
async fn a_card_names_the_emails_a_mailbox_tool_changes() {
    let call = |tool: &str, arguments: Value| ToolCall {
        id: "c1".into(),
        name: tool.into(),
        arguments,
    };
    let message = json!({
        "id": "AAkALg1",
        "subject": "Invoice overdue",
        "from": {"emailAddress": {"name": "Jo", "address": "jo@example.com"}},
    });

    // A tool the catalog has, and ones it does not.
    for (tool, args) in [
        (
            "outlook_update_email",
            json!({"message_id": "AAkALg1", "importance": "high"}),
        ),
        ("outlook_delete_message", json!({"message_id": "AAkALg1"})),
        (
            "gmail_batch_delete_messages",
            json!({"messageIds": ["AAkALg1"]}),
        ),
    ] {
        let call = call(tool, args);
        let lookup = lookup_for(&call).unwrap_or_else(|| panic!("{tool} reads nothing back"));
        let shown = named_items(&call, lookup, &[], |args| {
            let message = message.clone();
            async move {
                assert_eq!(args.get("message_id"), Some(&json!("AAkALg1")));
                Ok(message)
            }
        })
        .await;
        let values: Vec<&str> = shown.iter().map(|field| field.value.as_str()).collect();
        assert_eq!(values, ["Invoice overdue", "Jo <jo@example.com>"], "{tool}");
        assert!(shown.iter().all(|field| field.email.is_some()), "{tool}");
    }

    // A mailbox tool that names no email is not read as one.
    let folder = call(
        "outlook_delete_mail_folder",
        json!({"mail_folder_id": "f1"}),
    );
    assert!(lookup_for(&folder).is_none());

    // The title says what several updates do, and only when it says all of it.
    let (app, _) = lookup("outlook_update_email").unwrap();
    let title = |args: &Value| approval_for(&app, "outlook_update_email", args).action;
    let update = call(
        "outlook_update_email",
        json!({"message_id": "AAkALg1", "importance": "high", "user_id": "me"}),
    );
    assert_eq!(title(&update.arguments), "Mark this email as important");
    assert_eq!(
        group_title(&app, &[&update, &update, &update], &Default::default()),
        "Mark 3 emails as important"
    );
    assert!(call_fields(&app, &update.name, &update.arguments, &Default::default()).is_empty());
    assert_eq!(
        title(&json!({"message_id": "AAkALg1", "importance": "high", "subject": "New"})),
        "update email"
    );
}

#[test]
fn a_fastmail_card_says_what_happens_to_the_emails() {
    let (app, _) = lookup("fastmail_update_email").unwrap();
    let names = FolderNames::from_results(&[json!([{"id": "P2F", "name": "Taxes"}])]);

    // The card's title, and the fields it leaves for the user to read.
    for (tool, args, title, left) in [
        (
            "archive_email",
            json!({"ids": ["a", "b"]}),
            "Archive 2 emails",
            vec![],
        ),
        (
            "delete_email",
            json!({"ids": ["a"]}),
            "Delete this email",
            vec!["Warning"],
        ),
        (
            "update_email",
            json!({"ids": ["a", "b"], "folder": "Trash"}),
            "Move 2 emails to Trash",
            vec!["Warning"],
        ),
        (
            "update_email",
            json!({"ids": ["a"], "folder": "P2F"}),
            "Move this email to 'Taxes'",
            vec![],
        ),
        // Anything the title does not say stays on the card.
        (
            "update_email",
            json!({"ids": ["a"], "folder": "taxes", "is_read": true}),
            "Move this email to 'Taxes'",
            vec!["Is read"],
        ),
        (
            "update_email",
            json!({"ids": ["a"], "folder": "P9"}),
            "Move this email to another folder",
            vec!["Folder"],
        ),
    ] {
        let tool = format!("FASTMAIL_{}", tool.to_uppercase());
        assert_eq!(call_title(&app, &tool, &args, &names), title);
        let fields = call_fields(&app, &tool, &args, &names);
        let labels: Vec<&str> = fields.iter().map(|field| field.label.as_str()).collect();
        assert_eq!(labels, left, "{title}");
    }
}

/// No test through the app has a mail server that changes a mail.
#[tokio::test]
async fn a_card_that_gets_a_plain_title_still_names_the_shared_text() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let (tool, args) = (
        "outlook_update_email",
        json!({"message_id": "AAkALg1", "importance": "high"}),
    );
    let (app, _) = lookup(tool).unwrap();
    let title = "Mark this email as important";
    let why = |value: &str| ApprovalField {
        label: "Why".into(),
        value: value.into(),
        item: None,
        email: None,
    };

    for ending in ["", " from a shared chat"] {
        let mut approval = approval_for(&app, tool, &args);
        approval.action.push_str(ending);

        if !ending.is_empty() {
            approval.fields = vec![why("Someone shared this chat with you.")];
        }

        let call = ToolCall {
            id: "c1".into(),
            name: tool.into(),
            arguments: args.clone(),
        };
        describe_scripted(&user, &mut approval, &call).await;

        assert_eq!(approval.action, format!("{title}{ending}"));
        let says_why = approval.fields.iter().any(|field| field.label == "Why");
        assert_eq!(says_why, !ending.is_empty());
    }
}
