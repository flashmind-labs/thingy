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
