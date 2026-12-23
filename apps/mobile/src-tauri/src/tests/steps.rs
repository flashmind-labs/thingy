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
