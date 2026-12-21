use super::*;
use chrono::TimeZone;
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
    let log = log(&[done(tools::shell::SERVER_NAME, &args, output)], madrid());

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
        .map(|n| json!({"id": format!("m{n}"), "addMailboxIds": ["Archive"]}))
        .collect();
    let calls: Vec<DoneCall<'_>> = args
        .iter()
        .map(|args| done("FASTMAIL_UPDATE_EMAIL", args, "{\"successful\":true}"))
        .collect();
    let log = log(&calls, madrid());

    assert_eq!(log.len(), 1, "{log:?}");
    assert!(
        log[0].starts_with("14:05 22 times, all done: Fastmail"),
        "{log:?}"
    );
}

#[test]
fn failures_say_why_and_noise_is_left_out() {
    let args = json!({"to": "ana@example.com", "subject": "Lunch"});
    let mut sent = done(
        "FASTMAIL_SEND_EMAIL",
        &args,
        "{\"successful\":false,\"error\":\"quota\"}",
    );
    sent.success = false;
    let nothing = json!({});
    let calls = [sent, done(tools::SUGGEST_REPLIES, &nothing, "[]")];
    let log = log(&calls, madrid());

    assert_eq!(log.len(), 1, "{log:?}");
    assert!(log[0].contains("Fastmail"), "{log:?}");
    assert!(log[0].contains("failed:"), "{log:?}");
    assert!(log[0].contains("quota"), "{log:?}");
}

#[test]
fn attached_files_and_agents_are_named() {
    let file = json!({"path": "/srv/reports/march.pdf", "caption": "March report"});
    let agent = json!({"task": "Compare three flights to Lisbon"});
    let calls = [
        done(tools::files::NAME, &file, "{\"id\":\"a1\"}"),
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
fn a_declined_call_says_the_user_did_not_allow_it() {
    let args = json!({"to": "ana@example.com"});
    let mut sent = done("FASTMAIL_SEND_EMAIL", &args, DENIED);
    sent.success = false;
    let log = log(&[sent], madrid());

    assert!(log[0].ends_with("the user did not allow it"), "{log:?}");
}

#[test]
fn device_commands_and_files_say_where() {
    let on_mac = json!({"command": "ls ~/Desktop", "device": "Sam's Mac"});
    let here = json!({"command": "uptime"});
    let sent = json!({"source": {"path": "~/a.pdf", "device": "mac"}});
    let saved = json!({"source": {"file_id": "f1"}, "name": "a.pdf", "to": {"device": "mac", "path": "~/Documents/a.pdf"}});
    let calls = [
        done(
            tools::shell::NAME,
            &on_mac,
            "Exit code 0.\nstdout:\na.txt\nstderr: (nothing)",
        ),
        done(
            tools::shell::NAME,
            &here,
            "Exit code 0.\nstdout:\nup\nstderr: (nothing)",
        ),
        done(tools::file::NAME, &sent, "{\"id\":\"a1\"}"),
        done(tools::file::NAME, &saved, "saved"),
    ];
    let log = log(&calls, madrid());

    assert!(
        log[0].contains("ran `ls ~/Desktop` on Sam's Mac"),
        "{log:?}"
    );
    assert!(log[1].contains("ran `uptime` on the server"), "{log:?}");
    assert!(log[2].contains("sent the user the file ~/a.pdf"), "{log:?}");
    assert!(
        log[3].contains("saved the file a.pdf on mac ~/Documents/a.pdf"),
        "{log:?}"
    );
}
