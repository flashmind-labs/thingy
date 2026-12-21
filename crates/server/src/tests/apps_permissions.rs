use super::{
    actions::{MAX_ACTION_VALUE_CHARS, describe_action},
    guard::{Check, READ_ONLY, check, classify},
    records::*,
    *,
};
use crate::{
    apps::catalog_app,
    protocol::{AppTools, EmailRef, HistoryEntry, MailApp, PermissionLevel, ToolKind},
    store::{AppPermissionRow, ChatAllow},
};
use async_trait::async_trait;
use flashmind::{
    core::{Conversation, ConversationEntry, EntryKind},
    types::{
        ToolCall,
        tool::{Tool, ToolContext, ToolResult},
    },
};
use serde_json::{Map, Value, json};
use std::{collections::HashSet, sync::Arc};

#[test]
fn tools_are_classified_by_app() {
    let (app, acts) = lookup("GMAIL_SEND_EMAIL").unwrap();
    assert_eq!((app.as_ref(), acts), ("gmail", Acts::Always));
    assert_eq!(lookup("GMAIL_FETCH_EMAILS").unwrap().1, Acts::Never);
    let (app, acts) = lookup("FASTMAIL_UPDATE_EMAIL").unwrap();
    assert_eq!((app.as_ref(), acts), ("fastmail", Acts::WhenMoving));
    assert!(lookup("open_maps").is_none());
    // A tool of a server the user added always asks.
    let (app, acts) = lookup("MCP_MY-NOTES_SEARCH_PAGES").unwrap();
    assert_eq!((app.as_ref(), acts), ("mcp_my-notes", Acts::Always));
    assert_eq!(app.name(), "My notes");
    assert_eq!(
        action_name(&app, "MCP_MY-NOTES_SEARCH_PAGES"),
        "search pages"
    );
    assert!(call_acts("MCP_MY-NOTES_SEARCH_PAGES", &Value::Null).is_none());
    assert!(lookup("MCP_").is_none());
    // GitHub's notifications only read; using the Mac's Chrome never asks.
    let (app, acts) = lookup("GITHUB_LIST_NOTIFICATIONS").unwrap();
    assert_eq!((app.as_ref(), acts), ("github", Acts::Never));
    assert_eq!(
        lookup("GITHUB_CREATE_AN_ISSUE_COMMENT").unwrap().1,
        Acts::Always
    );
    assert_eq!(lookup("chrome_click").unwrap().1, Acts::Never);
    assert_eq!(lookup("mac_click").unwrap().1, Acts::Always);
}

#[test]
fn a_read_back_finds_the_record_and_not_a_person_named_like_the_owner() {
    let call = ToolCall {
        id: "comment".into(),
        name: "GITHUB_CREATE_AN_ISSUE_COMMENT".into(),
        arguments: json!({"owner": "ana", "repo": "notes", "issue_number": 7, "body": "On it"}),
    };
    let lookup = LOOKUPS
        .iter()
        .find(|l| l.tools.contains(&"GITHUB_CREATE_AN_ISSUE_COMMENT"))
        .unwrap();
    let args = read_args(lookup, &call.arguments).remove(0);
    assert_eq!(
        Value::Object(args.clone()),
        json!({"owner": "ana", "repo": "notes", "issue_number": 7})
    );
    let issue = json!({"number": 7, "title": "Sync breaks", "user": {"login": "ana"}});
    let shown = record_fields(read_record_of(&issue, &args, &call), &call);
    assert_eq!(shown[0].label, "Title");
    assert_eq!(shown[0].value, "Sync breaks");

    // A notification thread keeps its title under `subject`.
    let thread = json!({
        "id": "9",
        "reason": "mention",
        "repository": {"full_name": "ana/notes"},
        "subject": {"title": "Release 0.4", "type": "PullRequest"}
    });
    let mut args = Map::new();
    args.insert("thread_id".into(), json!(9));
    let shown = record_fields(read_record_of(&thread, &args, &call), &call);
    assert_eq!(shown[0].value, "Release 0.4");
}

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

#[test]
fn the_chat_machine_log_tool_has_no_card_and_no_rule() {
    assert!(lookup("machine_log").is_none());
}

#[test]
fn only_tools_that_never_act_are_read_tools() {
    let none = HashSet::new();
    assert_eq!(read_tool_app("gmail_fetch_emails", &none), Some("gmail"));
    assert_eq!(read_tool_app("GMAIL_SEND_EMAIL", &none), None);
    assert_eq!(read_tool_app("FASTMAIL_UPDATE_EMAIL", &none), None);
    assert_eq!(read_tool_app("MCP_MY-NOTES_SEARCH_PAGES", &none), None);
    assert_eq!(read_tool_app("open_maps", &none), None);
    let hinted = HashSet::from([ToolSlug::new("GMAIL_FETCH_EMAILS")]);
    assert_eq!(read_tool_app("GMAIL_FETCH_EMAILS", &hinted), None);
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

#[test]
fn project_tools_are_known_and_can_be_allowed_always() {
    let (app, acts) = lookup("project_plan").unwrap();
    assert_eq!((app.as_ref(), acts), ("project", Acts::Never));
    assert_eq!(app.name(), "Project");
    assert!(lookup("PROJECT_WORKER").is_some());
    assert!(lookup("PROJECT_OTHER").is_none());
    let saved = row(
        &PROJECT_APP,
        PermissionLevel::Ask {},
        vec![
            "PROJECT_PLAN".into(),
            "PROJECT_TASKS_DROP".into(),
            "PROJECT_TASKS".into(),
            "PROJECT_SETUP".into(),
            "EXEC".into(),
            "GMAIL_SEND_EMAIL".into(),
        ],
    );
    assert_eq!(
        saved.allowed,
        ["EXEC", "PROJECT_PLAN", "PROJECT_TASKS_DROP"]
    );
}

#[test]
fn hints_add_asking() {
    assert!(hinted_to_act(&[
        "openWorldHint".into(),
        "createHint".into()
    ]));
    assert!(hinted_to_act(&["destructiveHint".into()]));
    assert!(!hinted_to_act(&[
        "updateHint".into(),
        "openWorldHint".into()
    ]));
    let hinted: HashSet<ToolSlug> = [ToolSlug::new("GMAIL_FETCH_EMAILS")].into();
    assert_eq!(
        classify("gmail_fetch_emails", &hinted).unwrap().1,
        Acts::Always
    );
    // A read the catalog checked stays a read whatever its tags say.
    let hinted: HashSet<ToolSlug> = [ToolSlug::new("SLACK_OPEN_DM")].into();
    assert_eq!(classify("slack_open_dm", &hinted).unwrap().1, Acts::Never);
    // An update-only catalog action keeps asking without a hint.
    assert_eq!(
        classify("gmail_move_to_trash", &HashSet::new()).unwrap().1,
        Acts::Always
    );
}

#[test]
fn closing_open_calls_gives_each_a_result() {
    let call = |id: &str| ToolCall {
        id: id.into(),
        name: "GMAIL_SEND_EMAIL".into(),
        arguments: json!({}),
    };
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("hi"));
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![call("a"), call("b")],
        None,
    ));
    conversation.add(ConversationEntry::tool("a", "sent"));
    close_open_calls(&mut conversation, SUPERSEDED);
    assert!(open_calls(&conversation).is_empty());
    // Sanitizing for the model keeps the call now that it has a result.
    conversation.sanitize();
    let kept = conversation.entries().iter().any(|entry| {
        matches!(&entry.kind, EntryKind::Tool { call_id, output, .. } if call_id == "b" && output == SUPERSEDED)
    });
    assert!(kept);
}

#[test]
fn a_session_stopped_on_a_call_shows_its_card() {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("Send the email"));
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "send".into(),
            name: "gmail_send_email".into(),
            arguments: json!({"recipient_email": "a@example.com", "subject": "Stay"}),
        }],
        None,
    ));
    let Some(HistoryEntry::Approval { query_id, approval }) =
        waiting_approval(&conversation, false)
    else {
        panic!("expected the open call's card");
    };
    assert_eq!(query_id, "send");
    assert_eq!(
        (approval.app.as_str(), approval.action.as_str()),
        ("Gmail", "send email")
    );
    let labels: Vec<&str> = approval.fields.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(labels, ["Warning", "Recipient email", "Subject"]);
    conversation.add(ConversationEntry::tool("send", DENIED));
    assert!(waiting_approval(&conversation, false).is_none());
}

#[test]
fn only_a_project_chat_shows_a_parked_exec_as_project() {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("Run the tests"));
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "run".into(),
            name: "exec".into(),
            arguments: json!({"command": "cargo test"}),
        }],
        None,
    ));
    assert!(waiting_approval(&conversation, false).is_none());
    let Some(HistoryEntry::Approval { approval, .. }) = waiting_approval(&conversation, true)
    else {
        panic!("expected the project card");
    };
    assert_eq!(approval.app, "Project");
    assert!(lookup("exec").is_none());
    assert!(lookup("process").is_none());
    assert_eq!(lookup_in("exec", true).unwrap().0.as_ref(), "project");
    assert_eq!(
        lookup_in("project_plan", false).unwrap().0.as_ref(),
        "project"
    );
}

#[test]
fn a_card_says_which_email_an_id_names() {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "find".into(),
            name: "gmail_fetch_emails".into(),
            arguments: json!({"query": "in:inbox"}),
        }],
        None,
    ));
    let found = json!({"data": {"messages": [
        {"messageId": "m1", "subject": "Renew example.com", "sender": "Registrar <billing@example.com>"},
        {"messageId": "m2", "subject": "New listings", "sender": "alerts@example.com"},
    ]}});
    conversation.add(ConversationEntry::tool("find", found.to_string()));
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "trash".into(),
            name: "gmail_move_to_trash".into(),
            arguments: json!({"message_id": "m2"}),
        }],
        None,
    ));
    let Some(HistoryEntry::Approval { approval, .. }) = waiting_approval(&conversation, false)
    else {
        panic!("expected the open call's card");
    };
    let shown: Vec<_> = approval
        .fields
        .iter()
        .map(|f| (f.label.as_str(), f.value.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("Warning", "Deletes or moves to the bin"),
            ("Subject", "New listings"),
            ("From", "alerts@example.com")
        ]
    );
    let call = find_call("trash", &conversation).unwrap();
    assert_eq!(records(call, &conversation).len(), 2);
}

#[test]
fn a_read_takes_the_ids_a_call_names() {
    let lookup = |tool| LOOKUPS.iter().find(|l| l.tools.contains(&tool)).unwrap();
    let reads = read_args(
        lookup("FASTMAIL_DELETE_EMAIL"),
        &json!({"ids": ["M1", "", "M2"]}),
    );
    assert_eq!(
        reads,
        [json!({"id": "M1"}), json!({"id": "M2"})].map(|v| v.as_object().unwrap().clone())
    );
    let reads = read_args(
        lookup("GOOGLECALENDAR_DELETE_EVENT"),
        &json!({"event_id": "e1", "calendar_id": "primary", "send_updates": "all"}),
    );
    assert_eq!(
        Value::Object(reads[0].clone()),
        json!({"event_id": "e1", "calendar_id": "primary"})
    );
    let reads = read_args(
        lookup("ONE_DRIVE_MOVE_ITEM"),
        &json!({"itemId": "i1", "driveId": "d1", "parentReference": {"id": "p"}}),
    );
    assert_eq!(
        Value::Object(reads[0].clone()),
        json!({"item_id": "i1", "drive_id": "d1"})
    );
    assert!(read_args(lookup("NOTION_UPDATE_PAGE"), &json!({})).is_empty());
    // Every tool listed is one that asks, so a renamed slug fails here.
    for tool in LOOKUPS.iter().flat_map(|l| l.tools) {
        let acts = call_acts(tool, &json!({"folder": "x"})).is_some_and(|(_, acts)| acts);
        assert!(acts, "{tool} is not an acting tool");
    }
}

#[test]
fn values_at_the_limit_are_not_marked_cut() {
    let exact = "a".repeat(MAX_VALUE_CHARS);
    assert_eq!(fields(&json!({ "body": exact }))[0].value, exact);
    let long = "é".repeat(MAX_VALUE_CHARS + 1);
    let shown = &fields(&json!({ "body": long }))[0].value;
    assert_eq!(shown.chars().count(), MAX_VALUE_CHARS + 3);
    assert!(shown.ends_with("é..."));
    let gmail = catalog_app("gmail").expect("gmail is in the catalog");
    let call = ToolCall {
        id: "send".into(),
        name: "GMAIL_SEND_EMAIL".into(),
        arguments: json!({ "subject": "s".repeat(MAX_ACTION_VALUE_CHARS) }),
    };
    let action = describe_action(&ToolApp::Catalog(gmail), &call, &Conversation::new());
    assert!(!action.contains("..."), "{action}");
}

#[test]
fn actions_are_the_calls_that_acted_and_went_through() {
    let call = |id: &str, name: &str, arguments| ToolCall {
        id: id.into(),
        name: name.into(),
        arguments,
    };
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("Email Jo about lunch"));
    let since = conversation.entries()[0].timestamp;
    let email = json!({"recipient_email": "jo@example.com", "subject": "Lunch", "body": "See you at noon."});
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![
            call("read", "GMAIL_FETCH_EMAILS", json!({})),
            call("sent", "GMAIL_SEND_EMAIL", email.clone()),
            call("denied", "GMAIL_SEND_EMAIL", email.clone()),
            call("read_only", "GMAIL_SEND_EMAIL", email.clone()),
            call("failed", "GMAIL_SEND_EMAIL", email),
        ],
        None,
    ));
    conversation.add(ConversationEntry::tool("read", "[]"));
    conversation.add(ConversationEntry::tool("sent", r#"{"successful": true}"#));
    conversation.add(ConversationEntry::tool("denied", DENIED));
    conversation.add(ConversationEntry::tool(
        "read_only",
        format!("{READ_ONLY} Gmail to read only."),
    ));
    conversation.add(ConversationEntry::tool(
        "failed",
        r#"{"successful": false, "error": "quota"}"#,
    ));
    let actions = actions_since(&conversation, since, &ServerHints::new());
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert!(actions[0].starts_with("Gmail: "), "{}", actions[0]);
    assert!(actions[0].contains("jo@example.com"), "{}", actions[0]);
    assert!(actions[0].contains("Lunch"), "{}", actions[0]);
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
        Approved(approved.into_iter().map(str::to_owned).collect()),
        &HashSet::new(),
        &ServerHints::new(),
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

#[test]
fn a_tool_named_for_a_write_is_a_write() {
    const VERBS: &[&str] = &[
        "SEND", "REPLY", "POST", "CREATE", "INSERT", "ADD", "UPDATE", "PATCH", "MODIFY", "MOVE",
        "ARCHIVE", "DELETE", "TRASH", "RSVP", "ACCEPT", "DECLINE",
    ];

    for tool in every_tool() {
        let named_for_write = tool.split('_').any(|word| VERBS.contains(&word));

        if named_for_write {
            assert_ne!(lookup(&tool).unwrap().1, READS, "{tool} reads by name only");
        }
    }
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
        assert_eq!(
            approval.fields[0].value,
            Risk::Unknown.to_string(),
            "{tool}"
        );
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
async fn a_composio_tag_makes_a_listed_read_ask() {
    let token = tokio_util::sync::CancellationToken::new();

    for (tool, tagged, expected) in [
        ("GMAIL_FETCH_EMAILS", false, "runs"),
        ("GMAIL_FETCH_EMAILS", true, "asks"),
        // The catalog's answer for opening a DM holds over the tag.
        ("SLACK_OPEN_DM", true, "runs"),
    ] {
        let hinted: HashSet<ToolSlug> = tagged.then(|| ToolSlug::new(tool)).into_iter().collect();
        let guarded = guard(
            vec![Arc::new(Named(tool))],
            Rules::default(),
            Approved::default(),
            &hinted,
            &ServerHints::new(),
            None,
        );
        let result = guarded[0]
            .execute(ToolContext::new("call", json!({}), None, &token))
            .await
            .unwrap();
        let did = if result.is_interrupt() {
            "asks"
        } else {
            "runs"
        };
        assert_eq!(did, expected, "{tool} tagged={tagged}");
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

#[tokio::test]
async fn mail_flags_and_labels_run_and_moves_ask() {
    const FASTMAIL: &str = "FASTMAIL_UPDATE_EMAIL";
    const GMAIL: &str = "GMAIL_BATCH_MODIFY_MESSAGES";
    const OUTLOOK: &str = "OUTLOOK_MOVE_MESSAGE";
    let cases = [
        (FASTMAIL, json!({"ids": ["M1"], "isRead": true}), "runs"),
        (FASTMAIL, json!({"ids": ["M1"], "isRead": false}), "runs"),
        (FASTMAIL, json!({"ids": ["M1"], "isFlagged": true}), "runs"),
        (
            FASTMAIL,
            json!({"ids": ["M1"], "keywords": {"receipt": true}}),
            "runs",
        ),
        (
            FASTMAIL,
            json!({"ids": ["M1"], "isRead": true, "folder": null}),
            "runs",
        ),
        (
            FASTMAIL,
            json!({"ids": ["M1"], "folder": "Receipts"}),
            "asks",
        ),
        (FASTMAIL, json!({"ids": ["M1"], "folder": "Trash"}), "asks"),
        (FASTMAIL, json!({"ids": ["M1"], "folder": "Junk"}), "asks"),
        // A move asks even when the same call also flags.
        (
            FASTMAIL,
            json!({"ids": ["M1"], "isRead": true, "folder": "Archive"}),
            "asks",
        ),
        // Arguments Thingy cannot read are taken to move.
        (FASTMAIL, json!("folder=Trash"), "asks"),
        (
            GMAIL,
            json!({"messageIds": ["m1"], "removeLabelIds": ["UNREAD"]}),
            "runs",
        ),
        (
            GMAIL,
            json!({"messageIds": ["m1"], "addLabelIds": ["STARRED"]}),
            "runs",
        ),
        (
            GMAIL,
            json!({"messageIds": ["m1"], "addLabelIds": ["Label_12"]}),
            "runs",
        ),
        (
            GMAIL,
            json!({"messageIds": ["m1"], "addLabelIds": ["INBOX"]}),
            "runs",
        ),
        (
            GMAIL,
            json!({"messageIds": ["m1"], "addLabelIds": ["TRASH"]}),
            "asks",
        ),
        (
            GMAIL,
            json!({"messageIds": ["m1"], "addLabelIds": ["SPAM"]}),
            "asks",
        ),
        // Taking the inbox label off archives.
        (
            GMAIL,
            json!({"messageIds": ["m1"], "removeLabelIds": ["INBOX"]}),
            "asks",
        ),
        (
            GMAIL,
            json!({"messageIds": ["m1"], "addLabelIds": ["Label_12"], "removeLabelIds": ["UNREAD", "INBOX"]}),
            "asks",
        ),
        (
            "gmail_batch_modify_messages",
            json!({"messageIds": ["m1"], "addLabelIds": ["TRASH"]}),
            "asks",
        ),
        // Outlook's only mail change is a move.
        (
            OUTLOOK,
            json!({"message_id": "m1", "destination_id": "archive"}),
            "asks",
        ),
        (
            OUTLOOK,
            json!({"message_id": "m1", "destination_id": "deleteditems"}),
            "asks",
        ),
    ];

    for (tool, args, expected) in cases {
        assert_eq!(
            decide_with(tool, args.clone(), Rules::default(), None).await,
            Some(expected),
            "{tool} {args}"
        );
        // `call_acts` follows the same line.
        let acts = call_acts(tool, &args).unwrap().1;
        assert_eq!(acts, expected == "asks", "{tool} {args}");
    }

    // Tools that delete, archive or send ask whatever the arguments.
    for tool in [
        "FASTMAIL_ARCHIVE_EMAIL",
        "FASTMAIL_DELETE_EMAIL",
        "FASTMAIL_SEND_EMAIL",
        "GMAIL_MOVE_TO_TRASH",
        "GMAIL_SEND_EMAIL",
        "GMAIL_REPLY_TO_THREAD",
        "OUTLOOK_SEND_EMAIL",
        "OUTLOOK_REPLY_EMAIL",
    ] {
        let flag = json!({"ids": ["M1"], "isRead": true});
        assert_eq!(
            decide_with(tool, flag, Rules::default(), None).await,
            Some("asks"),
            "{tool}"
        );
    }
}

#[tokio::test]
async fn allowing_a_mail_move_and_a_flag_change_stay_apart() {
    const FASTMAIL: &str = "FASTMAIL_UPDATE_EMAIL";
    const GMAIL: &str = "GMAIL_BATCH_MODIFY_MESSAGES";
    let flag = json!({"ids": ["M1"], "isRead": true});
    let moved = json!({"ids": ["M1"], "folder": "Trash"});
    let ask = PermissionLevel::Ask {};

    // A flag change runs without a card, so it has no "always allow" to give: the move still asks.
    let token = tokio_util::sync::CancellationToken::new();
    let guarded = guard(
        vec![Arc::new(Named(FASTMAIL))],
        Rules::default(),
        Approved::default(),
        &HashSet::new(),
        &ServerHints::new(),
        None,
    );

    for (args, asks) in [(&flag, false), (&moved, true), (&flag, false)] {
        let result = guarded[0]
            .execute(ToolContext::new("call", args.clone(), None, &token))
            .await
            .unwrap();
        assert_eq!(result.is_interrupt(), asks, "{args}");
    }

    // The user's yes to one flag call is not a yes to a move.
    assert_eq!(
        decide_with(FASTMAIL, moved.clone(), Rules::default(), Some("other")).await,
        Some("asks")
    );
    assert_eq!(
        decide_with(FASTMAIL, moved.clone(), Rules::default(), Some("call")).await,
        Some("runs")
    );

    // "Always allow" on the move lets moves run, and only that tool's.
    let always = level_of("fastmail", ask, &[FASTMAIL]);
    assert_eq!(
        decide_with(FASTMAIL, moved.clone(), always.clone(), None).await,
        Some("runs")
    );
    assert_eq!(
        decide("FASTMAIL_DELETE_EMAIL", always, None).await,
        Some("asks")
    );
    let other = level_of("fastmail", ask, &["FASTMAIL_ARCHIVE_EMAIL"]);
    assert_eq!(
        decide_with(FASTMAIL, moved.clone(), other, None).await,
        Some("asks")
    );
    let gmail = level_of("gmail", ask, &[GMAIL]);
    assert_eq!(
        decide_with(FASTMAIL, moved.clone(), gmail, None).await,
        Some("asks")
    );

    // The move can be allowed always from the app's page, and its card still warns of the bin.
    let fastmail = catalog_app("fastmail").unwrap();
    let actions = app_permissions(fastmail, &Rules::default()).actions;
    assert!(actions.iter().any(|action| action.tool == FASTMAIL));
    let (app, _) = lookup(FASTMAIL).unwrap();
    let card = approval_for(&app, FASTMAIL, &moved);
    assert_eq!(card.fields[0].label, "Warning");

    // Read only takes the tool away, flags included, and an untrusted turn never gets it.
    let read_only = level_of("fastmail", PermissionLevel::ReadOnly {}, &[]);
    assert_eq!(
        decide_with(FASTMAIL, flag.clone(), read_only, None).await,
        None
    );
    assert!(read_tools_only(vec![Arc::new(Named(GMAIL))], &HashSet::new()).is_empty());

    // Composio tagging Gmail's label tool as destructive does not make a label change ask.
    let hinted = HashSet::from([ToolSlug::new(GMAIL)]);
    assert_eq!(classify(GMAIL, &hinted).unwrap().1, MOVING);
    let guarded = guard(
        vec![Arc::new(Named(GMAIL))],
        Rules::default(),
        Approved::default(),
        &hinted,
        &ServerHints::new(),
        None,
    );

    for (args, asks) in [
        (
            json!({"messageIds": ["m1"], "removeLabelIds": ["UNREAD"]}),
            false,
        ),
        (
            json!({"messageIds": ["m1"], "addLabelIds": ["TRASH"]}),
            true,
        ),
    ] {
        let result = guarded[0]
            .execute(ToolContext::new("call", args.clone(), None, &token))
            .await
            .unwrap();
        assert_eq!(result.is_interrupt(), asks, "{args}");
    }
}

#[test]
fn a_card_warns_when_the_call_sends_or_deletes() {
    let none = json!({});
    let cases = [
        ("GMAIL_SEND_EMAIL", none.clone(), Some(Risk::Sends)),
        ("gmail_reply_to_thread", none.clone(), Some(Risk::Sends)),
        ("SLACK_SEND_MESSAGE", none.clone(), Some(Risk::Sends)),
        ("FASTMAIL_RSVP_EVENT", none.clone(), Some(Risk::Sends)),
        ("GMAIL_MOVE_TO_TRASH", none.clone(), Some(Risk::Deletes)),
        ("FASTMAIL_DELETE_CONTACT", none.clone(), Some(Risk::Deletes)),
        (
            "GOOGLECALENDAR_DELETE_EVENT",
            none.clone(),
            Some(Risk::Deletes),
        ),
        // A move or a label deletes only when it names the bin.
        (
            "GMAIL_BATCH_MODIFY_MESSAGES",
            json!({"messageIds": ["m1"], "addLabelIds": ["TRASH"]}),
            Some(Risk::Deletes),
        ),
        (
            "GMAIL_BATCH_MODIFY_MESSAGES",
            json!({"messageIds": ["m1"], "removeLabelIds": ["UNREAD"]}),
            None,
        ),
        (
            "FASTMAIL_UPDATE_EMAIL",
            json!({"ids": ["M1"], "folder": "Trash"}),
            Some(Risk::Deletes),
        ),
        (
            "FASTMAIL_UPDATE_EMAIL",
            json!({"ids": ["M1"], "folder": "Receipts"}),
            None,
        ),
        (
            "FASTMAIL_UPDATE_EMAIL",
            json!({"ids": ["M1"], "isRead": true}),
            None,
        ),
        (
            "OUTLOOK_MOVE_MESSAGE",
            json!({"message_id": "m1", "destination_id": "deleteditems"}),
            Some(Risk::Deletes),
        ),
        ("GOOGLECALENDAR_CREATE_EVENT", none.clone(), None),
        ("NOTION_UPDATE_PAGE", none.clone(), None),
        ("FASTMAIL_ARCHIVE_EMAIL", none.clone(), None),
        ("MCP_NOTES_SEARCH_PAGES", none.clone(), Some(Risk::Unknown)),
        ("GMAIL_DELETE_DRAFT", none, Some(Risk::Unknown)),
    ];

    for (tool, args, expected) in cases {
        let (app, _) = lookup(tool).unwrap();
        assert_eq!(
            risk(&app, &ToolSlug::new(tool), &args),
            expected,
            "{tool} {args}"
        );
        let first = approval_for(&app, tool, &args).fields.into_iter().next();
        let warned = first
            .filter(|field| field.label == "Warning")
            .map(|field| field.value);
        assert_eq!(
            warned,
            expected.map(|risk| risk.to_string()),
            "{tool} {args}"
        );
    }

    // Every tool a warning names is one that asks, so a renamed slug fails here.
    for tool in SENDS.iter().chain(DELETES).chain(MOVES) {
        assert_ne!(lookup(tool).unwrap().1, READS, "{tool}");
        assert!(CLASSES.iter().any(|(known, _)| known == tool), "{tool}");
    }
}

#[tokio::test]
async fn a_batch_is_one_card_that_counts_and_names_the_mail() {
    let ids: Vec<String> = (1..=40).map(|n| format!("m{n}")).collect();
    let args = json!({"messageIds": ids, "addLabelIds": ["TRASH"]});
    // One call names all forty, so the user answers once.
    assert_eq!(
        decide_with(
            "GMAIL_BATCH_MODIFY_MESSAGES",
            args.clone(),
            Rules::default(),
            None
        )
        .await,
        Some("asks")
    );
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "find".into(),
            name: "gmail_fetch_emails".into(),
            arguments: json!({"query": "older_than:1y"}),
        }],
        None,
    ));
    let found = json!({"data": {"messages": [
        {"messageId": "m1", "subject": "Renew example.com", "sender": "billing@example.com"},
        {"messageId": "m2", "subject": "New listings", "sender": "alerts@example.com"},
    ]}});
    conversation.add(ConversationEntry::tool("find", found.to_string()));
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "bin".into(),
            name: "gmail_batch_modify_messages".into(),
            arguments: args,
        }],
        None,
    ));
    let Some(HistoryEntry::Approval { approval, query_id }) =
        waiting_approval(&conversation, false)
    else {
        panic!("expected the batch's card");
    };
    assert_eq!(query_id, "bin");
    // The title says what the batch does and to how many, so the labels and count are not repeated.
    assert_eq!(approval.action, "Move 40 emails to Trash");
    let shown: Vec<_> = approval
        .fields
        .iter()
        .map(|f| (f.label.as_str(), f.value.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("Warning", "Deletes or moves to the bin"),
            ("Subject", "Renew example.com"),
            ("From", "billing@example.com"),
            ("Subject", "New listings"),
            ("From", "alerts@example.com"),
            ("And", "38 more"),
        ]
    );
    // Each email is its own item.
    let items: Vec<_> = approval.fields.iter().map(|f| f.item).collect();
    assert_eq!(items, [None, Some(1), Some(1), Some(2), Some(2), None]);
    // No bare ID reaches the card.
    assert!(shown.iter().all(|(_, value)| !value.contains("m17")));
    // Fastmail's delete counts the same way.
    let approval = approval_for(
        &lookup("FASTMAIL_DELETE_EMAIL").unwrap().0,
        "FASTMAIL_DELETE_EMAIL",
        &json!({"ids": ["M1", "M2", "M3"]}),
    );
    let shown: Vec<_> = approval
        .fields
        .iter()
        .map(|f| (f.label.as_str(), f.value.as_str()))
        .collect();
    assert_eq!(
        shown,
        [("Warning", "Deletes or moves to the bin"), ("Items", "3")]
    );
}

#[test]
fn the_mac_acts_as_one_app_and_its_card_names_the_request() {
    assert!(matches!(
        lookup("mac_click"),
        Some((ToolApp::Mac, Acts::Always))
    ));
    assert!(matches!(
        lookup("MAC_LOOK"),
        Some((ToolApp::Mac, Acts::Never))
    ));

    // An allow of any Mac action is kept as the one that covers them all.
    let mut rules = mac_asks(&[]);
    rules.allow_in_chat(vec![ChatAllow {
        app: "mac".into(),
        tool: MAC_RULE.into(),
    }]);
    assert!(matches!(
        check(&rules, &ToolApp::Mac, MAC_RULE, &Value::Null),
        Check::Run
    ));
    assert!(matches!(
        check(&mac_asks(&[]), &ToolApp::Mac, MAC_RULE, &Value::Null),
        Check::Ask(_)
    ));

    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("Add milk to my shopping note"));
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "click".into(),
            name: "mac_click".into(),
            arguments: json!({"element": 3}),
        }],
        None,
    ));
    let Some(HistoryEntry::Approval { approval, .. }) = waiting_approval(&conversation, false)
    else {
        panic!("expected the Mac card");
    };
    assert_eq!(
        (approval.app.as_str(), approval.action.as_str()),
        ("Mac", "use your Mac")
    );
    let fields: Vec<(&str, &str)> = approval
        .fields
        .iter()
        .map(|f| (f.label.as_str(), f.value.as_str()))
        .collect();
    assert_eq!(
        fields,
        [
            ("For", "Add milk to my shopping note"),
            ("First step", "click element 3")
        ]
    );
}

#[test]
fn a_list_of_objects_shows_its_count_and_each_as_an_item() {
    let args = json!({
        "folder": "Receipts",
        "messages": [
            {"id": "e1", "to": "sam@example.com", "subject": "Your order", "priority": 2},
            {"id": "e2", "subject": "Trip booked", "from": "travel@example.com"},
            {"id": "e3"},
        ],
    });
    let shown: Vec<_> = fields(&args)
        .into_iter()
        .map(|f| (f.label, f.value, f.item))
        .collect();
    let field =
        |label: &str, value: &str, item: Option<u32>| (label.to_owned(), value.to_owned(), item);
    assert_eq!(
        shown,
        [
            field("Folder", "Receipts", None),
            field("Messages", "3", None),
            field("Subject", "Your order", Some(1)),
            field("Priority", "2", Some(1)),
            field("To", "sam@example.com", Some(1)),
            field("Subject", "Trip booked", Some(2)),
            field("From", "travel@example.com", Some(2)),
        ]
    );
    // Recipients stay one line.
    let to = fields(&json!({"to": [{"name": "Sam", "email": "sam@example.com"}]}));
    assert_eq!(to.len(), 1);
    assert_eq!(
        (to[0].value.as_str(), to[0].item),
        ("Sam <sam@example.com>", None)
    );
}

#[test]
fn appended_items_follow_the_cards_own() {
    let field = |label: &str, item: Option<u32>| ApprovalField {
        label: label.to_owned(),
        value: "text".to_owned(),
        item,
        email: None,
    };
    let mut card = vec![field("Folder", None), field("Subject", Some(1))];
    append_fields(
        &mut card,
        vec![
            field("Subject", Some(1)),
            field("Subject", Some(2)),
            field("And", None),
        ],
    );
    let items: Vec<_> = card.iter().map(|f| f.item).collect();
    assert_eq!(items, [None, Some(1), Some(2), Some(3), None]);
}

#[tokio::test]
async fn an_added_servers_word_decides_what_its_tool_does() {
    const UNKNOWN: &str = "Thingy does not know this tool, so it may change or delete things";
    const DESTROYS: &str = "Its server says this tool can delete or overwrite things";
    const SENDS: &str = "Goes to other people and cannot be taken back";

    /// One call of an added server's tool, or of Gmail's, under one level.
    struct Case {
        tool: &'static str,
        said: Option<ServerHint>,
        level: PermissionLevel,
        /// `None` when the turn does not get the tool.
        does: Option<&'static str>,
        /// The first line of the card, when it asks.
        warning: Option<&'static str>,
    }

    let ask = PermissionLevel::Ask {};
    let read_only = PermissionLevel::ReadOnly {};
    let allow = PermissionLevel::Allow {};
    let search = "MCP_NOTES_SEARCH_PAGES";
    let delete = "MCP_NOTES_DELETE_PAGE";
    let reads = Some(ServerHint::ReadOnly);
    let destroys = Some(ServerHint::Destructive);
    let case = |tool, said, level, does, warning| Case {
        tool,
        said,
        level,
        does,
        warning,
    };
    let cases = [
        // A tool its server calls read only is a read under every level.
        case(search, reads, ask, Some("runs"), None),
        case(search, reads, read_only, Some("runs"), None),
        case(search, reads, allow, Some("runs"), None),
        // One it calls destructive asks, and the card says what the server said.
        case(delete, destroys, ask, Some("asks"), Some(DESTROYS)),
        case(delete, destroys, read_only, None, None),
        case(delete, destroys, allow, Some("runs"), None),
        // One it says nothing of stays a write, whatever its name sounds like.
        case(search, None, ask, Some("asks"), Some(UNKNOWN)),
        case(search, None, read_only, None, None),
        case(search, None, allow, Some("runs"), None),
        // Only an added server's word counts: a catalog tool keeps its class.
        case("GMAIL_SEND_EMAIL", reads, ask, Some("asks"), Some(SENDS)),
        case("GMAIL_FETCH_EMAILS", destroys, ask, Some("runs"), None),
    ];
    let token = tokio_util::sync::CancellationToken::new();

    for case in cases {
        let Case {
            tool, said, level, ..
        } = case;
        let app = lookup(tool).unwrap().0;
        let said: ServerHints = said
            .map(|hint| (ToolSlug::new(tool), hint))
            .into_iter()
            .collect();
        let guarded = guard(
            vec![Arc::new(Named(tool))],
            level_of(app.as_ref(), level, &[]),
            Approved::default(),
            &HashSet::new(),
            &said,
            None,
        );
        let result = match guarded.first() {
            Some(tool) => Some(
                tool.execute(ToolContext::new("call", json!({}), None, &token))
                    .await
                    .unwrap(),
            ),
            None => None,
        };
        let does = result.as_ref().map(|result| {
            if result.is_interrupt() {
                "asks"
            } else {
                "runs"
            }
        });
        let payload = result.as_ref().and_then(|result| result.payload());
        let warning = payload
            .as_ref()
            .and_then(|payload| payload.as_any().downcast_ref::<ApprovalPayload>())
            .and_then(|payload| payload.approval.fields.first())
            .filter(|field| field.label == "Warning")
            .map(|field| field.value.as_str());
        assert_eq!(
            (does, warning),
            (case.does, case.warning),
            "{tool} said={said:?} level={level:?}"
        );
    }
}

#[test]
fn a_read_of_an_added_server_is_not_logged_as_an_action() {
    let search = "MCP_NOTES_SEARCH_PAGES";
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("Find the lunch page"));
    let since = conversation.entries()[0].timestamp;
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "search".into(),
            name: search.into(),
            arguments: json!({"query": "lunch"}),
        }],
        None,
    ));
    conversation.add(ConversationEntry::tool("search", "[]"));

    let cases = [
        (Some(ServerHint::ReadOnly), 0),
        (Some(ServerHint::Destructive), 1),
        (None, 1),
    ];

    for (said, logged) in cases {
        let hints: ServerHints = said
            .map(|hint| (ToolSlug::new(search), hint))
            .into_iter()
            .collect();
        let actions = actions_since(&conversation, since, &hints);
        assert_eq!(actions.len(), logged, "said={said:?} {actions:?}");
    }
}

/// Rules where the user set the Mac to ask, allowing only `allowed`.
fn mac_asks(allowed: &[&str]) -> Rules {
    Rules::from(vec![AppPermissionRow {
        app: MAC_APP.into(),
        level: PermissionLevel::Ask {},
        allowed: allowed.iter().map(|&tool| tool.to_owned()).collect(),
    }])
}

fn kinds(tools: &AppTools) -> Vec<(&str, ToolKind, bool)> {
    tools
        .tools
        .iter()
        .map(|tool| (tool.tool.as_str(), tool.kind, tool.allowed))
        .collect()
}

#[test]
fn settings_group_an_apps_tools_by_what_they_do() {
    let gmail = catalog_app("gmail").unwrap();
    let listed = app_tools(gmail, &Rules::default());
    let shown = kinds(&listed);
    assert!(shown.contains(&("GMAIL_FETCH_EMAILS", ToolKind::Reads {}, true)));
    assert!(shown.contains(&("GMAIL_SEND_EMAIL", ToolKind::Destroys {}, false)));
    assert!(shown.contains(&("GMAIL_MOVE_TO_TRASH", ToolKind::Destroys {}, false)));
    assert!(shown.contains(&("GMAIL_BATCH_MODIFY_MESSAGES", ToolKind::Acts {}, false)));
    let send = listed
        .tools
        .iter()
        .find(|tool| tool.tool == "GMAIL_SEND_EMAIL")
        .unwrap();
    assert_eq!(send.label, "Send email");

    // A tool the user allowed runs without asking; read only turns every action off.
    let allowed = Rules::from(vec![row(
        gmail,
        PermissionLevel::Ask {},
        vec!["GMAIL_SEND_EMAIL".into(), "GMAIL_FETCH_EMAILS".into()],
    )]);
    assert!(kinds(&app_tools(gmail, &allowed)).contains(&(
        "GMAIL_SEND_EMAIL",
        ToolKind::Destroys {},
        true
    )));

    let fastmail = app_tools(catalog_app("fastmail").unwrap(), &Rules::default());
    let fastmail = kinds(&fastmail);
    assert!(fastmail.contains(&("FASTMAIL_DELETE_EMAIL", ToolKind::Destroys {}, false)));
    assert!(fastmail.contains(&("FASTMAIL_READ_EMAIL", ToolKind::Reads {}, true)));
}

#[test]
fn an_added_servers_tools_follow_its_hints_and_the_users_picks() {
    let tools = [
        ServerTool {
            name: "list_notes".into(),
            slug: ToolSlug::new("MCP_NOTES_LIST_NOTES"),
            hint: Some(ServerHint::ReadOnly),
        },
        ServerTool {
            name: "add_note".into(),
            slug: ToolSlug::new("MCP_NOTES_ADD_NOTE"),
            hint: None,
        },
        ServerTool {
            name: "drop_all".into(),
            slug: ToolSlug::new("MCP_NOTES_DROP_ALL"),
            hint: Some(ServerHint::Destructive),
        },
    ];
    let listed = added_tools("mcp_notes", &tools, &Rules::default());
    assert_eq!(
        kinds(&listed),
        [
            ("MCP_NOTES_LIST_NOTES", ToolKind::Reads {}, true),
            ("MCP_NOTES_ADD_NOTE", ToolKind::Acts {}, false),
            ("MCP_NOTES_DROP_ALL", ToolKind::Destroys {}, false),
        ]
    );
    assert_eq!(listed.tools[1].label, "Add note");
    assert_eq!(listed.tools[1].name, "add_note");

    // Reads and tools it does not have are not kept as allowed.
    let saved = tools_row(
        "mcp_notes",
        PermissionLevel::Ask {},
        vec![
            "MCP_NOTES_DROP_ALL".into(),
            "MCP_NOTES_LIST_NOTES".into(),
            "MCP_OTHER_X".into(),
        ],
        &added_actions(&tools),
    );
    assert_eq!(saved.allowed, ["MCP_NOTES_DROP_ALL"]);
    let rules = Rules::from(vec![saved]);
    assert!(kinds(&added_tools("mcp_notes", &tools, &rules)).contains(&(
        "MCP_NOTES_DROP_ALL",
        ToolKind::Destroys {},
        true
    )));
    let (app, _) = lookup("MCP_NOTES_DROP_ALL").unwrap();
    assert!(matches!(
        check(&rules, &app, "MCP_NOTES_DROP_ALL", &Value::Null),
        Check::Run
    ));
    assert!(matches!(
        check(&rules, &app, "MCP_NOTES_ADD_NOTE", &Value::Null),
        Check::Ask(_)
    ));
}

#[test]
fn the_mac_runs_without_asking_until_the_user_says_to_ask() {
    use crate::tools::mac::MacTool;

    let free = mac_free(&Rules::default()).unwrap();
    assert!(free.contains(&MacTool::Click) && free.contains(&MacTool::Open));
    assert!(!free.contains(&MacTool::Look));
    assert_eq!(
        mac_tools(&Rules::default()).level,
        PermissionLevel::Allow {}
    );

    let some = mac_asks(&["MAC_CLICK"]);
    assert_eq!(mac_free(&some).unwrap(), HashSet::from([MacTool::Click]));
    let listed = mac_tools(&some);
    let shown = kinds(&listed);
    assert!(shown.contains(&("MAC_CLICK", ToolKind::Mac {}, true)));
    assert!(shown.contains(&("MAC_OPEN", ToolKind::Mac {}, false)));
    assert!(shown.contains(&("MAC_LOOK", ToolKind::Reads {}, true)));

    // "Always" on a Mac card allows every action.
    let always = mac_asks(&[MAC_RULE]);
    assert_eq!(mac_free(&always).unwrap().len(), 5);
    assert!(mac_tools(&always).tools.iter().all(|tool| tool.allowed));

    let off = Rules::from(vec![tools_row(
        MAC_APP,
        PermissionLevel::ReadOnly {},
        vec![],
        &mac_actions(),
    )]);
    assert!(mac_free(&off).is_none());
}

fn move_call(id: &str, message: &str, to: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: "outlook_move_message".into(),
        arguments: json!({"message_id": message, "destination_id": to}),
    }
}

#[test]
fn one_answer_covers_the_open_calls_of_its_tool() {
    let send = ToolCall {
        id: "send".into(),
        name: "OUTLOOK_SEND_EMAIL".into(),
        arguments: json!({}),
    };
    let click = ToolCall {
        id: "click".into(),
        name: "mac_click".into(),
        arguments: json!({}),
    };
    let open = vec![
        move_call("a", "m1", "archive"),
        send.clone(),
        move_call("b", "m2", "archive"),
        click.clone(),
        ToolCall {
            name: "OUTLOOK_MOVE_MESSAGE".into(),
            ..move_call("c", "m3", "archive")
        },
    ];
    let ids = |answered: &str| -> Vec<String> {
        approval_group(&open, answered)
            .into_iter()
            .map(|call| call.id.clone())
            .collect()
    };

    // Names differ only in case between Composio's wrappers and the rules.
    assert_eq!(ids("b"), ["a", "b", "c"]);
    assert_eq!(ids("send"), ["send"]);
    // The Mac asks once per action, outside the app rules.
    assert_eq!(ids("click"), ["click"]);
    assert!(ids("gone").is_empty());
}

#[test]
fn a_card_for_many_moves_lists_each_email_as_an_item() {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "find".into(),
            name: "outlook_query_emails".into(),
            arguments: json!({"folder": "inbox"}),
        }],
        None,
    ));
    let found = json!({"data": {"value": [
        {"id": "m1", "subject": "Your receipt", "from": "shop@example.com"},
        {"id": "m2", "subject": "Weekly digest", "from": "news@example.com"},
    ]}});
    conversation.add(ConversationEntry::tool("find", found.to_string()));
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![
            move_call("a", "m1", "archive"),
            move_call("b", "m2", "deleteditems"),
            move_call("c", "m3", "archive"),
        ],
        None,
    ));

    let Some(HistoryEntry::Approval { approval, query_id }) =
        waiting_approval(&conversation, false)
    else {
        panic!("expected one card for the moves");
    };

    assert_eq!(query_id, "a");
    assert_eq!(
        (approval.app.as_str(), approval.action.as_str()),
        ("Outlook", "move message")
    );
    let shown: Vec<_> = approval
        .fields
        .iter()
        .map(|f| (f.label.as_str(), f.value.as_str(), f.item))
        .collect();
    assert_eq!(
        shown,
        [
            // One of them bins its email, so the card says so first.
            ("Warning", "Deletes or moves to the bin", None),
            ("Subject", "Your receipt", Some(1)),
            ("From", "shop@example.com", Some(1)),
            // The moves go different places, so each says where in plain words.
            ("Action", "Archive this email", Some(1)),
            ("Subject", "Weekly digest", Some(2)),
            ("From", "news@example.com", Some(2)),
            ("Action", "Move this email to Deleted Items", Some(2)),
            // An email no result named shows the ID the call gives.
            ("Message", "m3", Some(3)),
            ("Action", "Archive this email", Some(3)),
        ]
    );

    // A move answered leaves the card to the rest.
    conversation.add(ConversationEntry::tool("a", "moved"));
    let Some(HistoryEntry::Approval { approval, query_id }) =
        waiting_approval(&conversation, false)
    else {
        panic!("expected the card for the rest");
    };
    assert_eq!(query_id, "b");
    assert_eq!(approval.fields.iter().filter_map(|f| f.item).max(), Some(2));
    // Moves that all go one place are one plain title, and the items do not repeat it.
    let mut same = Conversation::new();
    same.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![
            move_call("a", "m1", "archive"),
            move_call("c", "m3", "archive"),
        ],
        None,
    ));
    let Some(HistoryEntry::Approval { approval, .. }) = waiting_approval(&same, false) else {
        panic!("expected one card for the moves");
    };
    assert_eq!(approval.action, "Archive 2 emails");
    assert!(
        approval
            .fields
            .iter()
            .all(|f| f.label != "Action" && f.label != "Destination")
    );
}

#[tokio::test]
async fn an_answer_runs_every_call_its_card_listed_and_no_other() {
    let token = tokio_util::sync::CancellationToken::new();
    let guarded = guard(
        vec![Arc::new(Named("OUTLOOK_MOVE_MESSAGE"))],
        Rules::default(),
        Approved(HashSet::from(["a".to_owned(), "b".to_owned()])),
        &HashSet::new(),
        &ServerHints::new(),
        None,
    );
    let tool = guarded.first().unwrap();

    for (id, asks) in [("a", false), ("b", false), ("c", true)] {
        let args = json!({"message_id": "m1", "destination_id": "archive"});
        let result = tool
            .execute(ToolContext::new(id, args, None, &token))
            .await
            .unwrap();
        assert_eq!(result.is_interrupt(), asks, "{id}");
    }
}

#[test]
fn a_batch_says_how_many_items_it_acts_on() {
    let guarded = guard(
        vec![Arc::new(Named("OUTLOOK_BATCH_MOVE_MESSAGES"))],
        Rules::default(),
        Approved::default(),
        &HashSet::new(),
        &ServerHints::new(),
        None,
    );
    let tool = guarded.first().unwrap();
    let ids: Vec<String> = (1..=20).map(|n| format!("m{n}")).collect();

    assert_eq!(
        tool.humanize(&json!({"message_ids": ids, "destination_id": "archive"})),
        "20 items"
    );
    // One email is not a batch.
    assert_ne!(
        tool.humanize(&json!({"message_ids": ["m1"], "destination_id": "archive"})),
        "1 items"
    );
    // Its warning holds when it bins mail.
    let (app, acts) = lookup("OUTLOOK_BATCH_MOVE_MESSAGES").unwrap();
    assert_eq!(acts, Acts::Always);
    assert_eq!(
        risk(
            &app,
            &ToolSlug::new("OUTLOOK_BATCH_MOVE_MESSAGES"),
            &json!({"message_ids": ["m1", "m2"], "destination_id": "deleteditems"})
        ),
        Some(Risk::Deletes)
    );
}

fn batch_bin(ids: &[String]) -> ToolCall {
    ToolCall {
        id: "bin".into(),
        name: "GMAIL_BATCH_MODIFY_MESSAGES".into(),
        arguments: json!({"messageIds": ids, "addLabelIds": ["TRASH"]}),
    }
}

fn batch_lookup() -> &'static Lookup {
    LOOKUPS
        .iter()
        .find(|l| l.tools.contains(&"GMAIL_BATCH_MODIFY_MESSAGES"))
        .unwrap()
}

/// Each item's first field, as the desktop shows it, in item order.
fn item_lines(fields: &[ApprovalField]) -> Vec<(u32, String)> {
    let mut seen = HashSet::new();
    fields
        .iter()
        .filter_map(|f| Some((f.item?, f.value.clone())))
        .filter(|(item, _)| seen.insert(*item))
        .collect()
}

#[tokio::test]
async fn a_batch_card_lists_every_email_from_the_chat_or_read_back() {
    let ids: Vec<String> = (1..=6).map(|n| format!("m{n}")).collect();
    let known = vec![json!({"data": {"messages": [
        {"messageId": "m2", "subject": "New listings", "sender": "alerts@example.com"},
        {"messageId": "m5", "subject": "Renew example.com", "sender": "billing@example.com"},
    ]}})];
    let asked = std::sync::Mutex::new(Vec::new());
    let shown = named_items(&batch_bin(&ids), batch_lookup(), &known, |args| {
        let id = args["message_id"].as_str().unwrap().to_owned();
        asked.lock().unwrap().push(id.clone());
        async move {
            if id == "m4" {
                anyhow::bail!("not found");
            }

            Ok(json!({"messageId": id, "subject": format!("Read {id}")}))
        }
    })
    .await;

    // The chat's two and the read four, in the call's order; the one that failed still counts.
    assert_eq!(
        item_lines(&shown),
        [
            (1, "Read m1".to_owned()),
            (2, "New listings".to_owned()),
            (3, "Read m3".to_owned()),
            (4, "Could not read this one".to_owned()),
            (5, "Renew example.com".to_owned()),
            (6, "Read m6".to_owned()),
        ]
    );
    assert!(
        shown
            .iter()
            .any(|f| f.item == Some(4) && f.label == "ID" && f.value == "m4")
    );
    assert!(shown.iter().all(|f| f.label != "And"));
    let mut asked = asked.into_inner().unwrap();
    asked.sort();
    assert_eq!(asked, ["m1", "m3", "m4", "m6"]);
}

#[tokio::test(start_paused = true)]
async fn reads_that_finish_out_of_order_keep_the_calls_order() {
    let ids: Vec<String> = (1..=30).map(|n| format!("m{n}")).collect();
    let shown = named_items(&batch_bin(&ids), batch_lookup(), &[], |args| {
        let id = args["message_id"].as_str().unwrap().to_owned();
        let n: u64 = id[1..].parse().unwrap();
        async move {
            // Earlier ones take longer, so they finish last.
            tokio::time::sleep(std::time::Duration::from_millis(40 - n)).await;
            Ok(json!({"messageId": id, "subject": format!("Read {id}")}))
        }
    })
    .await;
    let expected: Vec<(u32, String)> = (1..=30).map(|n| (n, format!("Read m{n}"))).collect();
    assert_eq!(item_lines(&shown), expected);
}

#[tokio::test]
async fn only_a_batch_past_the_cap_says_how_many_more() {
    let ids: Vec<String> = (1..=150).map(|n| format!("m{n}")).collect();
    let shown = named_items(&batch_bin(&ids), batch_lookup(), &[], |args| {
        let id = args["message_id"].as_str().unwrap().to_owned();
        async move { Ok(json!({"messageId": id, "subject": "Hi"})) }
    })
    .await;
    assert_eq!(item_lines(&shown).len(), MAX_RECORDS);
    let more = shown.last().unwrap();
    assert_eq!(
        (more.label.as_str(), more.value.as_str(), more.item),
        ("And", "50 more", None)
    );
}

#[tokio::test]
async fn each_email_a_batch_names_carries_what_opens_it() {
    let ids: Vec<String> = vec!["m1".into(), "m2".into()];
    let shown = named_items(&batch_bin(&ids), batch_lookup(), &[], |args| {
        let id = args["message_id"].as_str().unwrap().to_owned();
        async move {
            if id == "m2" {
                anyhow::bail!("not found");
            }

            Ok(json!({"messageId": id, "subject": "Hi", "sender": "jo@example.com"}))
        }
    })
    .await;

    // Every field of an item names its email, one that could not be read too.
    for (item, id) in [(1, "m1"), (2, "m2")] {
        let fields: Vec<&ApprovalField> = shown.iter().filter(|f| f.item == Some(item)).collect();
        assert!(!fields.is_empty());
        assert!(fields.iter().all(|f| f.email
            == Some(EmailRef {
                app: MailApp::Gmail,
                id: id.to_owned(),
                account: None,
            })));
    }
}

#[tokio::test]
async fn a_fastmail_email_opens_in_the_account_the_call_acts_in() {
    let call = ToolCall {
        id: "c".into(),
        name: "FASTMAIL_DELETE_EMAIL".into(),
        arguments: json!({"ids": ["e1"], "account": "work"}),
    };
    let lookup = LOOKUPS
        .iter()
        .find(|l| l.tools.contains(&"FASTMAIL_DELETE_EMAIL"))
        .unwrap();
    let shown = named_items(&call, lookup, &[], |_| async {
        Ok(json!({"id": "e1", "subject": "Hi"}))
    })
    .await;
    let email = shown[0].email.clone().unwrap();
    assert_eq!(
        (email.app, email.id.as_str(), email.account.as_deref()),
        (MailApp::Fastmail, "e1", Some("work"))
    );
}

#[tokio::test]
async fn a_calendar_event_is_not_an_email() {
    let call = ToolCall {
        id: "c".into(),
        name: "GOOGLECALENDAR_DELETE_EVENT".into(),
        arguments: json!({"event_id": "ev1", "calendar_id": "primary"}),
    };
    let lookup = LOOKUPS
        .iter()
        .find(|l| l.tools.contains(&"GOOGLECALENDAR_DELETE_EVENT"))
        .unwrap();
    let shown = named_items(&call, lookup, &[], |_| async {
        Ok(json!({"id": "ev1", "summary": "Dentist"}))
    })
    .await;
    assert!(!shown.is_empty());
    assert!(shown.iter().all(|f| f.email.is_none()));
}

#[test]
fn an_id_argument_reads_as_what_it_names() {
    assert_eq!(field_label("destination_id"), "Destination");
    assert_eq!(field_label("destinationId"), "Destination");
    assert_eq!(field_label("messageIds"), "Messages");
    assert_eq!(field_label("ids"), "Items");
}

#[test]
fn a_card_rebuilt_from_the_chat_still_opens_its_emails() {
    let ids: Vec<String> = vec!["m1".into(), "m2".into()];
    let known = vec![json!({"data": {"messages": [
        {"messageId": "m1", "subject": "One", "sender": "a@example.com"},
        {"messageId": "m2", "subject": "Two", "sender": "b@example.com"},
    ]}})];
    let shown = known_records(&batch_bin(&ids), &known);
    let opened: Vec<(u32, String)> = shown
        .iter()
        .filter_map(|f| Some((f.item?, f.email.clone()?.id)))
        .collect();
    assert_eq!(
        opened,
        [
            (1, "m1".to_owned()),
            (1, "m1".to_owned()),
            (2, "m2".to_owned()),
            (2, "m2".to_owned()),
        ]
    );
}

/// A field as a card saved before items named their emails.
fn saved(label: &str, value: &str, item: Option<u32>) -> ApprovalField {
    ApprovalField {
        label: label.into(),
        value: value.into(),
        item,
        email: None,
    }
}

#[test]
fn a_card_saved_before_emails_opens_them_once_refreshed() {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "move".into(),
            name: "outlook_batch_move_messages".into(),
            arguments: json!({"message_ids": ["m1", "m2"], "destination_id": "archive"}),
        }],
        None,
    ));
    let mut fields = vec![
        saved("Destination id", "archive", None),
        saved("Messages", "2", None),
        saved("Subject", "Your receipt", Some(1)),
        saved("From", "shop@example.com", Some(1)),
        saved("Subject", "Weekly digest", Some(2)),
    ];

    assert!(refresh_saved(&mut fields, "move", &conversation));

    let outlook = |id: &str| {
        Some(EmailRef {
            app: MailApp::Outlook,
            id: id.to_owned(),
            account: None,
        })
    };
    let shown: Vec<(&str, Option<EmailRef>)> = fields
        .iter()
        .map(|f| (f.label.as_str(), f.email.clone()))
        .collect();
    assert_eq!(
        shown,
        [
            ("Destination", None),
            ("Messages", None),
            ("Subject", outlook("m1")),
            ("From", outlook("m1")),
            ("Subject", outlook("m2")),
        ]
    );
    // Done once, so the next start leaves it alone.
    assert!(!refresh_saved(&mut fields, "move", &conversation));
}

#[test]
fn a_saved_card_of_several_moves_opens_each_calls_email() {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![
            move_call("a", "m1", "archive"),
            move_call("b", "m2", "archive"),
        ],
        None,
    ));
    let mut fields = vec![
        saved("Subject", "Your receipt", Some(1)),
        saved("Destination id", "archive", Some(1)),
        saved("Subject", "Weekly digest", Some(2)),
        saved("Destination id", "archive", Some(2)),
    ];

    assert!(refresh_saved(&mut fields, "a", &conversation));

    let ids: Vec<(&str, Option<&str>)> = fields
        .iter()
        .map(|f| (f.label.as_str(), f.email.as_ref().map(|e| e.id.as_str())))
        .collect();
    assert_eq!(
        ids,
        [
            ("Subject", Some("m1")),
            ("Destination", Some("m1")),
            ("Subject", Some("m2")),
            ("Destination", Some("m2")),
        ]
    );
}

#[test]
fn a_saved_card_whose_call_is_gone_keeps_its_items_closed() {
    let mut fields = vec![saved("Subject", "Your receipt", Some(1))];
    assert!(!refresh_saved(&mut fields, "gone", &Conversation::new()));
    assert_eq!(fields[0].email, None);
}

/// An Outlook search answer as Composio returns it: each hit's message under `resource`.
fn outlook_search(hits: &[(&str, &str, &str)]) -> Value {
    let hits: Vec<Value> = hits
        .iter()
        .map(|(hit, subject, sender)| {
            json!({
                "hitId": hit,
                "rank": 1,
                "summary": "...the start of the body...",
                "resource": {
                    "@odata.type": "#microsoft.graph.message",
                    "subject": subject,
                    "from": {"emailAddress": {"name": "Jo", "address": sender}},
                    "bodyPreview": "the start of the body",
                },
            })
        })
        .collect();
    json!({"data": {"value": [{"hitsContainers": [{"hits": hits, "total": hits.len()}]}]}})
}

#[tokio::test]
async fn an_outlook_batch_finds_its_emails_in_the_chats_search_results() {
    let call = ToolCall {
        id: "move".into(),
        name: "OUTLOOK_BATCH_MOVE_MESSAGES".into(),
        arguments: json!({"message_ids": ["AQMk1", "AQMk2"], "destination_id": "archive"}),
    };
    let lookup = LOOKUPS
        .iter()
        .find(|l| l.tools.contains(&"OUTLOOK_BATCH_MOVE_MESSAGES"))
        .unwrap();
    let known = vec![outlook_search(&[
        ("AQMk1", "Invoice 12", "billing@example.com"),
        ("AQMk2", "Team lunch", "jo@example.com"),
    ])];
    let shown = named_items(&call, lookup, &known, |_| async {
        anyhow::bail!("nothing is read when the chat has it")
    })
    .await;

    // Each by its subject and sender, not the body snippet a hit's `summary` holds.
    let first: Vec<(&str, &str)> = shown
        .iter()
        .filter(|f| f.item == Some(1))
        .map(|f| (f.label.as_str(), f.value.as_str()))
        .collect();
    assert_eq!(
        first,
        [
            ("Subject", "Invoice 12"),
            ("From", "Jo <billing@example.com>")
        ]
    );
    assert_eq!(
        item_lines(&shown),
        [(1, "Invoice 12".to_owned()), (2, "Team lunch".to_owned())]
    );
}

#[test]
fn a_failed_read_says_what_the_provider_answered() {
    let response: flashmind::tools::composio::ExecuteResponse = serde_json::from_value(json!({
        "successful": false,
        "error": "Invalid message ID format: 'AQMk'. Ensure the ID has not been truncated.",
        "data": {"status_code": 400, "message": "Invalid message ID format"},
        "log_id": "log_abc",
    }))
    .unwrap();
    assert_eq!(
        failure_reason(&response),
        "status 400: Invalid message ID format: 'AQMk'. Ensure the ID has not been truncated. \
         (log log_abc)"
    );

    let bare: flashmind::tools::composio::ExecuteResponse =
        serde_json::from_value(json!({"successful": false, "data": {}})).unwrap();
    assert_eq!(failure_reason(&bare), "no reason given");
}

#[test]
fn a_label_card_names_the_users_label_from_the_chat() {
    let call = |id: &str| {
        ConversationEntry::assistant_with_tool_calls(
            "",
            vec![ToolCall {
                id: id.into(),
                name: "gmail_batch_modify_messages".into(),
                arguments: json!({
                    "userId": "me",
                    "messageIds": ["m1", "m2"],
                    "addLabelIds": ["Label_123"],
                }),
            }],
            None,
        )
    };
    let card = |conversation: &Conversation| match waiting_approval(conversation, false) {
        Some(HistoryEntry::Approval { approval, .. }) => approval,
        _ => panic!("expected the label's card"),
    };

    // With no name for the label, the card keeps the tool's title and its raw labels.
    let mut conversation = Conversation::new();
    conversation.add(call("unnamed"));
    let approval = card(&conversation);
    assert_eq!(approval.action, "batch modify messages");
    assert!(approval.fields.iter().any(|f| f.label == "Add labels"));

    let mut conversation = Conversation::new();
    let labels =
        json!({"data": {"labels": [{"id": "Label_123", "name": "Taxes", "type": "user"}]}});
    conversation.add(ConversationEntry::tool("labels", labels.to_string()));
    conversation.add(call("named"));
    let approval = card(&conversation);
    assert_eq!(approval.action, "Label 2 emails 'Taxes'");
    assert!(approval.fields.is_empty());
}

#[test]
fn an_answer_about_a_mac_save_is_kept_as_the_macs_save_action() {
    let (app, slug) = guard::rule_of(crate::tools::file::NAME, false).unwrap();
    assert_eq!((app.as_ref(), slug.as_ref()), (MAC_APP, MAC_SAVE_RULE));
    let (app, slug) = guard::rule_of("mac_click", false).unwrap();
    assert_eq!((app.as_ref(), slug.as_ref()), (MAC_APP, MAC_RULE));

    // The Mac's level alone never frees saves; their own allow or the one for all does.
    assert!(!mac_saves_free(&Rules::default()));
    assert!(!mac_saves_free(&mac_asks(&["MAC_CLICK"])));
    assert!(mac_saves_free(&mac_asks(&[MAC_SAVE_RULE])));
    assert!(mac_saves_free(&mac_asks(&[MAC_RULE])));

    let mut in_chat = Rules::default();
    in_chat.allow_in_chat(vec![ChatAllow {
        app: MAC_APP.into(),
        tool: MAC_SAVE_RULE.into(),
    }]);
    assert!(mac_saves_free(&in_chat));
    // Saving files frees no screen action.
    assert!(mac_free(&mac_asks(&[MAC_SAVE_RULE])).unwrap().is_empty());

    let off = Rules::from(vec![tools_row(
        MAC_APP,
        PermissionLevel::ReadOnly {},
        vec![MAC_SAVE_RULE.into()],
        &mac_actions(),
    )]);
    assert!(!mac_saves_free(&off));

    // Settings lists saves, so an Always can be taken back there.
    let listed = mac_tools(&mac_asks(&[MAC_SAVE_RULE]));
    assert!(kinds(&listed).contains(&(MAC_SAVE_RULE, ToolKind::Mac {}, true)));
}

#[test]
fn cards_show_links_without_their_query() {
    assert_eq!(
        shown_url("https://temp.abc.r2.cloudflarestorage.com/b/2026/x.pdf?X-Amz-Signature=s"),
        "temp.….r2.cloudflarestorage.com/…/x.pdf"
    );
    assert_eq!(
        shown_url("https://files.example/a.pdf#t"),
        "files.example/a.pdf"
    );
    assert_eq!(shown_url("https://files.example"), "files.example");
    assert_eq!(shown_url("not a link"), "not a link");

    let shown = fields(&json!({
        "link": "https://user:pw@example.com/a/b?token=secret",
        "plain": "https://example.com/a/b",
    }));
    let values: Vec<&str> = shown.iter().map(|field| field.value.as_str()).collect();
    assert_eq!(values, ["example.com/…/b", "https://example.com/a/b"]);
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

#[test]
fn a_card_over_several_calls_lists_each_calls_arguments_in_order() {
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("Send both"));
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![
            ToolCall {
                id: "one".into(),
                name: "gmail_send_email".into(),
                arguments: json!({"recipient_email": "a@example.com", "password": "pw"}),
            },
            ToolCall {
                id: "two".into(),
                name: "gmail_send_email".into(),
                arguments: json!({"recipient_email": "b@example.com"}),
            },
        ],
        None,
    ));
    let Some(HistoryEntry::Approval { approval, .. }) = waiting_approval(&conversation, false)
    else {
        panic!("expected the calls' card");
    };
    let shown: Value = serde_json::from_str(&approval.arguments).unwrap();
    assert_eq!(
        shown,
        json!([
            {"recipient_email": "a@example.com", "password": MASKED},
            {"recipient_email": "b@example.com"},
        ])
    );
}

#[tokio::test]
async fn a_parked_call_of_any_tool_carries_its_arguments() {
    let db = crate::store::TestDb::new().await.unwrap();
    let user = crate::account::user::User::for_test(db.store().await.unwrap(), "alice");
    let mut conversation = Conversation::new();
    conversation.add(ConversationEntry::user("Install it"));
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "run".into(),
            name: "run_command".into(),
            arguments: json!({"command": "brew install jq", "env": {"GITHUB_TOKEN": "ghp_1"}}),
        }],
        None,
    ));
    let mut approval = Approval {
        app: "Mac".into(),
        action: "run a command".into(),
        fields: Vec::new(),
        arguments: String::new(),
    };
    describe_parked(&user, &mut approval, "run", &conversation).await;
    let shown: Value = serde_json::from_str(&approval.arguments).unwrap();
    assert_eq!(
        shown,
        json!({"command": "brew install jq", "env": {"GITHUB_TOKEN": MASKED}})
    );
}
