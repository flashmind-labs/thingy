use super::*;

#[test]
fn attached_files_show_as_pictures_or_file_cards() {
    let picture = r#"{"action":"send_image","images":[{"file":{"id":"f5","name":"qr.png","mime":"image/png","size":120},"caption":"Scan to log in"}]}"#;
    let images = sent_images("attach_file", picture);
    assert_eq!(images.len(), 1);
    assert!(matches!(&images[0].source, ImageSource::File(file) if file.id == "f5"));
    assert_eq!(images[0].caption, "Scan to log in");
    assert!(sent_file("attach_file", picture).is_none());

    let zip = r#"{"action":"send_file","file":{"id":"f6","name":"backup.zip","mime":"application/zip","size":4096},"caption":""}"#;
    let file = sent_file("attach_file", zip).expect("a file card");
    assert_eq!(file.name, "backup.zip");
    assert!(sent_images("attach_file", zip).is_empty());
}

#[test]
fn a_spawned_agent_shows_its_task_end_and_calls_with_the_files_it_sent() {
    let output = r#"{"type":"agent","task":"Sort the inbox","status":"done","summary":"Moved 3.","steps":[
        {"call_id":"a1::c1","name":"GMAIL_FETCH_EMAILS","description":"","output":"{}","state":"done"},
        {"call_id":"a1::c2","name":"send_file","description":"Sending Pass.pdf","output":"{\"file\":{\"id\":\"f1\",\"name\":\"Pass.pdf\",\"mime\":\"application/pdf\",\"size\":26000}}","state":"done"},
        {"call_id":"a1::c3","name":"web_search","description":"","output":"","state":"failed"}]}"#;

    let agent = tool_step(SPAWN_AGENT, "a1", output, true)
        .agent
        .expect("a spawn_agent result shows its agent");

    assert_eq!(agent.task, "Sort the inbox");
    assert_eq!(agent.state, AgentState::Done);
    assert_eq!(agent.summary, "Moved 3.");
    // An older server names no title, model or time.
    assert_eq!((agent.title, agent.model, agent.ms), (None, None, None));
    let named = r#"{"type":"agent","task":"Sort","title":"Sort mail","model":"a/b","ms":1200,"status":"done"}"#;
    let named = tool_step(SPAWN_AGENT, "a2", named, true)
        .agent
        .expect("an agent");
    assert_eq!(named.title.as_deref(), Some("Sort mail"));
    assert_eq!(
        (named.model.as_deref(), named.ms),
        (Some("a/b"), Some(1200))
    );
    assert_eq!(agent.steps.len(), 3);
    assert_eq!(agent.steps[1].label.as_deref(), Some("Sending Pass.pdf"));
    assert_eq!(
        agent.steps[1].file.as_ref().map(|file| file.id.as_str()),
        Some("f1")
    );
    assert!(!agent.steps[2].success);
    // A result from before agents showed their calls is a plain step.
    assert!(
        tool_step(SPAWN_AGENT, "a1", "Started agent 3", true)
            .agent
            .is_none()
    );
}

#[test]
fn details_blank_secrets_and_stay_short() {
    let step = tool_step("web_search", "c1", "token=abcdef0123456789abcdef", true);
    assert!(!step.output.contains("abcdef0123456789"), "{}", step.output);
    assert!(step.output.contains("[redacted]"));

    let long = "é".repeat(DETAIL_MAX);
    let shown = detail(&long);
    assert!(shown.len() <= DETAIL_MAX);
    assert!(shown.chars().all(|c| c == 'é'));
}

#[test]
fn arguments_stay_json_with_their_secrets_blanked() {
    let shown = arguments_detail(
        r#"{"query":"tea","password":"hunter2hunter2","nested":{"note":"Bearer abcdefghijklmnop"},"n":3}"#,
    );
    let value: serde_json::Value = serde_json::from_str(&shown).expect("still JSON");
    assert_eq!(value["query"], "tea");
    assert_eq!(value["password"], "[redacted]");
    assert!(!shown.contains("abcdefghijklmnop"), "{shown}");
    assert_eq!(value["n"], 3);
    assert_eq!(arguments_detail(r#"{"query":"#), r#"{"query":"#);
}

#[test]
fn an_ask_user_result_redraws_its_card_answered() {
    let picked = r#"{"type":"choice","question":"Which account?","options":[{"label":"Work","description":"Office mail"},{"label":"Personal"}],"multi_select":false,"picked":["Work"],"typed":null}"#;
    let choice = tool_step(ASK_USER, "c1", picked, true)
        .choice
        .expect("an answered card");
    assert_eq!(choice.question, "Which account?");
    assert_eq!(choice.options[0].description, "Office mail");
    assert_eq!(choice.options[1].description, "");
    assert_eq!(choice.picked, ["Work"]);
    assert_eq!(choice.typed, None);

    let typed = r#"{"type":"choice","question":"Which?","options":[{"label":"A"},{"label":"B"}],"multi_select":true,"picked":[],"typed":"neither"}"#;
    let choice = tool_step(ASK_USER, "c1", typed, true)
        .choice
        .expect("a card");
    assert_eq!(choice.typed.as_deref(), Some("neither"));
    assert!(choice.multi_select);

    // The note to an app without cards, a failure and other tools draw none.
    assert!(
        tool_step(ASK_USER, "c1", "This app cannot show choice cards.", true)
            .choice
            .is_none()
    );
    assert!(tool_step(ASK_USER, "c1", picked, false).choice.is_none());
    assert!(tool_step("web_search", "c1", picked, true).choice.is_none());
}
