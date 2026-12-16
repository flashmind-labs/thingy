use super::*;
use chrono::TimeZone;
use flashmind::core::ConversationEntry;
use serde_json::json;

fn madrid() -> Tz {
    "Europe/Madrid".parse().expect("a zone")
}

fn at(minute: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 15, 13, minute, 0).unwrap()
}

fn done<'a>(name: &'a str, args: &'a Value, output: &'a str) -> DoneCall<'a> {
    DoneCall {
        name,
        args,
        description: None,
        action: None,
        output,
        success: true,
        at: at(5),
    }
}

#[test]
fn a_server_command_keeps_its_exit_code_and_the_end_of_its_output() {
    let args = json!({"command": "df -h /data"});
    let output =
        "Exit code 0.\nstdout:\nFilesystem Size Used\n/dev/sda1 100G 42G\nstderr: (nothing)";
    let log = log(&[done(tools::server_shell::NAME, &args, output)], madrid());

    assert_eq!(log.len(), 1, "{log:?}");
    assert!(
        log[0].starts_with("14:05 ran `df -h /data` on the server: Exit code 0."),
        "{log:?}"
    );
    assert!(log[0].contains("/dev/sda1 100G 42G"), "{log:?}");
    assert!(!log[0].contains("(nothing)"), "{log:?}");
}

#[test]
fn mac_steps_say_what_was_clicked_typed_and_opened_but_not_what_the_screen_showed() {
    let look = json!({});
    let click = json!({"element": 12});
    let typed = json!({"text": "Lunch on Friday?"});
    let open = json!({"target": "Notes"});
    let mut opened = done("mac_open", &open, "Done.");
    opened.description = Some("On the Mac: open Notes");
    let calls = [
        done(
            "mac_look",
            &look,
            "1 button \"Send\"\n2 field \"To\"\n3 text \"private note\"",
        ),
        done("mac_click", &click, "Clicked button \"New Message\"."),
        done("mac_type", &typed, "Done."),
        opened,
    ];
    let log = log(&calls, madrid());

    assert_eq!(
        log,
        vec![
            "14:05 looked at the Mac's screen",
            "14:05 Clicked button \"New Message\".",
            "14:05 typed \"Lunch on Friday?\" on the Mac",
            "14:05 On the Mac: open Notes",
        ]
    );
}

#[test]
fn a_typed_password_is_hidden() {
    let typed = json!({"text": "hunter2!Secret"});
    let log = log(&[done("mac_type", &typed, "Done.")], madrid());

    assert_eq!(log, vec!["14:05 typed [hidden text] on the Mac"]);
}

#[test]
fn repeated_steps_fold_into_one_line() {
    let args: Vec<Value> = (0..22)
        .map(|n| json!({"message_id": format!("m{n}"), "add_label_ids": ["Archive"]}))
        .collect();
    let calls: Vec<DoneCall<'_>> = args
        .iter()
        .map(|args| done("GMAIL_ADD_LABEL_TO_EMAIL", args, "{\"successful\":true}"))
        .collect();
    let log = log(&calls, madrid());

    assert_eq!(log.len(), 1, "{log:?}");
    assert!(
        log[0].starts_with("14:05 22 times, all done: Gmail"),
        "{log:?}"
    );
}

#[test]
fn failures_say_why_and_noise_is_left_out() {
    let args = json!({"to": "ana@example.com", "subject": "Lunch"});
    let mut sent = done(
        "GMAIL_SEND_EMAIL",
        &args,
        "{\"successful\":false,\"error\":\"quota\"}",
    );
    sent.success = false;
    let nothing = json!({});
    let calls = [sent, done(tools::SUGGEST_REPLIES, &nothing, "[]")];
    let log = log(&calls, madrid());

    assert_eq!(log.len(), 1, "{log:?}");
    assert!(log[0].contains("Gmail"), "{log:?}");
    assert!(log[0].contains("failed:"), "{log:?}");
    assert!(log[0].contains("quota"), "{log:?}");
}

#[test]
fn attached_files_and_agents_are_named() {
    let file = json!({"path": "/srv/reports/march.pdf", "caption": "March report"});
    let agent = json!({"task": "Compare three flights to Lisbon"});
    let calls = [
        done(tools::attach_file::NAME, &file, "{\"id\":\"a1\"}"),
        done(SPAWN_AGENT, &agent, "TAP 214 at 9:05 is cheapest, 89 EUR."),
    ];
    let log = log(&calls, madrid());

    assert_eq!(
        log[0],
        "14:05 sent the user the file /srv/reports/march.pdf (\"March report\"): done"
    );
    assert!(
        log[1].contains("Compare three flights to Lisbon"),
        "{log:?}"
    );
    assert!(log[1].contains("89 EUR"), "{log:?}");
}

#[test]
fn secrets_are_redacted() {
    let text = "password: hunter2 and api_key=abc123 with Bearer eyJhbGciOi.x \
                and token ghp_abcdefghijklmnopqrstuvwxyz0123 card 4111 1111 1111 1111 \
                https://example.com/cb?code=XYZ&state=1";
    let redacted = redact(text);

    for secret in ["hunter2", "abc123", "eyJhbGciOi", "ghp_", "4111", "XYZ"] {
        assert!(!redacted.contains(secret), "{secret} in {redacted}");
    }

    assert!(redacted.contains("state=1"), "{redacted}");
    assert_eq!(
        redact("Exit code 0. Moved 22 emails."),
        "Exit code 0. Moved 22 emails."
    );
}

#[test]
fn calls_since_pairs_each_result_with_its_call_and_its_outcome() {
    let mut conversation = Conversation::new();
    let call = |id: &str, name: &str| ToolCall {
        id: id.to_owned(),
        name: name.to_owned(),
        arguments: json!({"command": "uptime"}),
    };
    let before = Utc::now() - chrono::Duration::hours(1);
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![
            call("a", tools::server_shell::NAME),
            call("b", tools::server_shell::NAME),
        ],
        None,
    ));
    conversation.add(ConversationEntry::tool(
        "a",
        "Exit code 0.\nstdout:\nup 3 days",
    ));
    conversation.add(ConversationEntry::tool("b", "The command could not start."));
    let descriptions = HashMap::from([("a".to_owned(), "Running uptime".to_owned())]);
    let failed = HashSet::from(["b".to_owned()]);
    let calls = calls_since(&conversation, before, &descriptions, &failed);

    assert_eq!(calls.len(), 2);
    assert!(calls[0].success);
    assert_eq!(calls[0].description, Some("Running uptime"));
    assert!(!calls[1].success);
    assert!(
        calls_since(
            &conversation,
            Utc::now() + chrono::Duration::hours(1),
            &descriptions,
            &failed
        )
        .is_empty()
    );
}

#[test]
fn an_app_action_names_the_records_an_earlier_read_found() {
    let mut conversation = Conversation::new();
    let before = Utc::now() - chrono::Duration::hours(1);
    let read = ToolCall {
        id: "read".to_owned(),
        name: "GMAIL_FETCH_EMAILS".to_owned(),
        arguments: json!({"query": "from:ana"}),
    };
    let trash = ToolCall {
        id: "trash".to_owned(),
        name: "GMAIL_MOVE_TO_TRASH".to_owned(),
        arguments: json!({"message_id": "m1"}),
    };
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![read],
        None,
    ));
    conversation.add(ConversationEntry::tool(
        "read",
        r#"{"successful":true,"data":{"messages":[{"messageId":"m1","subject":"Quarterly numbers","sender":"ana@example.com"}]}}"#,
    ));
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![trash],
        None,
    ));
    conversation.add(ConversationEntry::tool("trash", r#"{"successful":true}"#));
    let descriptions = HashMap::new();
    let calls = calls_since(&conversation, before, &descriptions, &HashSet::new());
    let log = log(&calls, madrid());

    assert!(
        log.iter().any(|line| line.contains("Quarterly numbers")),
        "{log:?}"
    );
}

#[test]
fn a_declined_call_says_the_user_did_not_allow_it() {
    let args = json!({"to": "ana@example.com"});
    let mut sent = done("GMAIL_SEND_EMAIL", &args, DENIED);
    sent.success = false;
    let log = log(&[sent], madrid());

    assert!(log[0].ends_with("the user did not allow it"), "{log:?}");
}
