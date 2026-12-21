use super::*;

#[test]
fn with_labels_prefers_the_live_description() {
    let turns = vec![Turn::Assistant {
        at: None,
        steps: vec![
            ReplyStep::Tool(Box::new(tool_step(
                "memory",
                "c1",
                r#"{"stored":true}"#,
                true,
            ))),
            ReplyStep::Text {
                html: "<p>Saved.</p>".into(),
                text: "Saved.".into(),
            },
            ReplyStep::Tool(Box::new(tool_step(
                "memory",
                "c2",
                r#"{"stored":true}"#,
                true,
            ))),
        ],
        replies: Vec::new(),
        model: String::new(),
        cut_short: false,
        stopped: None,
    }];
    let labels = HashMap::from([("c1".to_owned(), "Remembering your flight".to_owned())]);
    let Turn::Assistant { steps, .. } = &with_labels(turns, labels)[0] else {
        panic!("an assistant turn stays one");
    };
    let labels: Vec<Option<&str>> = steps
        .iter()
        .filter_map(|step| match step {
            ReplyStep::Tool(tool) => Some(tool.label.as_deref()),
            _ => None,
        })
        .collect();
    assert_eq!(
        labels,
        [Some("Remembering your flight"), Some("Remembering")]
    );
}

#[test]
fn sent_file_reads_send_file_results_only() {
    let output = r#"{"action":"send_file","file":{"id":"f1","name":"Pass.pdf","mime":"application/pdf","size":26000}}"#;
    let file = sent_file(SEND_FILE, output).expect("a send_file result names its file");
    assert_eq!(file.id, "f1");
    assert_eq!(file.size, 26000);
    assert!(sent_file("web_search", output).is_none());
    assert!(sent_file(SEND_FILE, "failed").is_none());
}

#[test]
fn sent_images_reads_urls_and_kept_files() {
    let output = r#"{"action":"send_image","images":[{"url":"https://pics.example/a.jpg","caption":"A"},{"file":{"id":"f2","name":"chart.png","mime":"image/png","size":900},"caption":""}],"failed":[]}"#;
    let images = sent_images(SEND_IMAGE, output);
    assert_eq!(images.len(), 2);
    assert!(
        matches!(&images[0].source, ImageSource::Url(url) if url == "https://pics.example/a.jpg")
    );
    assert_eq!(images[0].caption, "A");
    assert!(matches!(&images[1].source, ImageSource::File(file) if file.id == "f2"));
    assert!(sent_images("web_search", output).is_empty());
    assert!(sent_images(SEND_IMAGE, "failed").is_empty());
}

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
fn a_picture_send_file_sent_shows_as_a_picture_and_its_file_stays_for_older_apps() {
    let picture = r#"{"action":"send_image","images":[{"file":{"id":"f7","name":"qr.png","mime":"image/png","size":120},"caption":""}],"file":{"id":"f7","name":"qr.png","mime":"image/png","size":120}}"#;
    let step = tool_step(SEND_FILE, "c1", picture, true);
    assert_eq!(step.images.len(), 1);
    assert!(matches!(&step.images[0].source, ImageSource::File(file) if file.id == "f7"));
    assert!(step.file.is_none());

    let pdf = r#"{"action":"send_file","file":{"id":"f8","name":"a.pdf","mime":"application/pdf","size":9},"caption":""}"#;
    let step = tool_step(SEND_FILE, "c2", pdf, true);
    assert!(step.images.is_empty());
    assert_eq!(step.file.expect("a file card").id, "f8");
}

#[test]
fn made_media_shows_like_sent_media() {
    let image = r#"{"action":"send_image","images":[{"file":{"id":"f3","name":"cat.png","mime":"image/png","size":900},"caption":""}],"provider":"OpenAI","model":"gpt-image-2","path":"cat.png"}"#;
    let images = sent_images("image_gen", image);
    assert_eq!(images.len(), 1);
    assert!(matches!(&images[0].source, ImageSource::File(file) if file.id == "f3"));
    let model = r#"{"action":"send_file","file":{"id":"f4","name":"cat.glb","mime":"model/gltf-binary","size":4000},"provider":"Meshy","model":"latest","path":"cat.glb"}"#;

    for tool in ["video_gen", "3d_gen"] {
        let file = sent_file(tool, model).expect("a made file is named like a sent one");
        assert_eq!(file.id, "f4");
    }
}

#[test]
fn shown_products_reads_show_products_results_only() {
    let output = r#"{"action":"show_products","products":[{"title":"Kettle","url":"https://shop.example/k","store":"shop.example","price":19.5,"currency":"USD"}]}"#;
    let cards = tool_step(SHOW_PRODUCTS, "c1", output, true)
        .products
        .expect("a show_products result has cards");
    assert_eq!(cards[0].price.as_deref(), Some("$19.50"));
    assert!(tool_step(SEND_FILE, "c1", output, true).products.is_none());
    assert!(
        tool_step(SHOW_PRODUCTS, "c1", "failed", true)
            .products
            .is_none()
    );
}

#[test]
fn shown_chart_reads_chart_results_only() {
    let output = r#"{"action":"show_stock_chart","chart":{"title":"AAPL","kind":"area","x":"time","categories":[],"unit":"USD","series":[{"name":"AAPL","points":[{"x":1.0,"y":2.0}]}],"stock":null,"source":"Yahoo Finance"}}"#;
    let chart = shown_chart(SHOW_STOCK_CHART, output).expect("a chart result has a chart");
    assert_eq!(chart.series[0].points.len(), 1);
    assert!(shown_chart(SHOW_PRODUCTS, output).is_none());
    assert!(shown_chart(SHOW_CHART, "failed").is_none());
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
fn with_arguments_fills_the_calls_the_server_kept() {
    let turns = vec![Turn::Assistant {
        at: None,
        steps: vec![
            ReplyStep::Tool(Box::new(tool_step("web_search", "c1", "[]", true))),
            ReplyStep::Tool(Box::new(tool_step("web_search", "c2", "[]", true))),
        ],
        replies: Vec::new(),
        model: String::new(),
        cut_short: false,
        stopped: None,
    }];
    let arguments = HashMap::from([("c1".to_owned(), r#"{"query":"tea"}"#.to_owned())]);
    let Turn::Assistant { steps, .. } = &with_arguments(turns, arguments)[0] else {
        panic!("an assistant turn stays one");
    };
    let shown: Vec<Option<&str>> = steps
        .iter()
        .filter_map(|step| match step {
            ReplyStep::Tool(step) => Some(step.arguments.as_deref()),
            _ => None,
        })
        .collect();
    assert_eq!(shown, [Some(r#"{"query":"tea"}"#), None]);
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
fn a_shown_card_is_fetched_by_its_call() {
    let output = "Shown: 1 email.\n- Ada: Your invoice";
    assert_eq!(
        tool_step("show", "c1", output, true).shown.as_deref(),
        Some("c1")
    );
    assert_eq!(
        tool_step("show", "c1", "Nothing could be shown", false).shown,
        None
    );
    assert_eq!(tool_step("show", "", output, true).shown, None);
    assert_eq!(tool_step("get_route", "c1", output, true).shown, None);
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

#[test]
fn history_keeps_the_reply_time() {
    let entry = HistoryEntry::Assistant {
        content: "Done.".into(),
        timestamp: 1234,
        tools: Vec::new(),
        memory_score: None,
        reasoning: String::new(),
        model: String::new(),
    };

    let reply = turn(entry, &mut Pictures::new(Ok(Vec::new())));
    assert!(matches!(reply, Turn::Assistant { at: Some(1234), .. }));
}
