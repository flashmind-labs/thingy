use super::*;

fn output(name: &str, output: &str) -> String {
    shown(HistoryTool {
        name: name.to_owned(),
        call_id: "c".to_owned(),
        output: output.to_owned(),
        success: true,
    })
    .output
}

#[test]
fn a_step_blanks_secrets_and_an_agents_result_stays_json() {
    let blanked = output("web_search", "token=abcdef0123456789abcdef");
    assert!(!blanked.contains("abcdef0123456789"), "{blanked}");

    let summary = "word ".repeat(3000);
    let agent = serde_json::json!({
        "type": "agent",
        "summary": summary,
        "steps": [{ "output": "Bearer abcdefghijklmnop" }],
    });
    let blanked = output(SPAWN_AGENT, &agent.to_string());
    let value: serde_json::Value = serde_json::from_str(&blanked).expect("still JSON");
    assert_eq!(value["summary"], summary);
    assert!(!blanked.contains("abcdefghijklmnop"), "{blanked}");
}

#[test]
fn a_sent_file_keeps_what_its_card_needs_and_no_more() {
    let output = r#"{"action":"send_file","file":{"id":"f1","name":"Plans.zip","mime":"application/zip","size":2048},"caption":"","token":"abc"}"#;
    let tool = shown(HistoryTool {
        name: "send_file".into(),
        call_id: "c".into(),
        output: output.into(),
        success: true,
    });

    let sent: serde_json::Value = serde_json::from_str(&tool.output).unwrap();
    assert_eq!(sent["file"]["name"], "Plans.zip");
    assert_eq!(sent["file"]["size"], 2048);
    assert!(!tool.output.contains("token"));
}
