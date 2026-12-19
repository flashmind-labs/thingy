use super::*;

#[test]
fn a_tool_result_hides_a_secret_and_its_encodings() {
    let secret = SecretString::from("hunter22");
    let scrub = Scrubber::new([&secret]);
    let mut result = ToolResult::success("call", "token hunter22 and aHVudGVyMjI=")
        .with_full_output("full hunter22".to_owned());

    hide(&mut result, &scrub);

    assert_eq!(result.output(), "token [secret] and [secret]");
    let ToolResult::Success { full_output, .. } = &result else {
        panic!("still a success");
    };
    assert_eq!(full_output.as_deref(), Some("full [secret]"));
}

#[test]
fn a_report_says_whether_the_session_still_runs() {
    let running = SessionRead {
        session: 2,
        output: "Password: ".into(),
        running: true,
        exit_code: None,
    };
    let said = report(&running, SessionHost::Mac);
    assert!(said.starts_with("Session mac-2 is running."), "{said}");
    assert!(said.contains(ASK_SECRET));
    assert!(said.ends_with("Password: "));

    let ended = SessionRead {
        session: 1,
        output: String::new(),
        running: false,
        exit_code: Some(0),
    };
    assert_eq!(
        report(&ended, SessionHost::Server),
        "Session server-1 ended with exit code 0.\nOutput:\n(nothing new)"
    );
}

#[test]
fn a_session_argument_names_its_host() {
    assert_eq!(
        session_arg(&json!({"session": "server-3"})),
        Ok(CommandSession {
            host: SessionHost::Server,
            number: 3,
        })
    );
    assert!(session_arg(&json!({"session": "laptop-3"})).is_err());
    assert!(session_arg(&json!({"session": "mac-x"})).is_err());
    assert!(session_arg(&json!({})).is_err());
}
