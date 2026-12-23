use super::*;
use flashmind::tools::mcp::McpToolAnnotations;

fn defs(names: &[&str]) -> Vec<McpToolDef> {
    names
        .iter()
        .map(|name| McpToolDef {
            name: (*name).to_owned(),
            description: None,
            input_schema: json!({"type": "object"}),
            annotations: McpToolAnnotations::default(),
        })
        .collect()
}

#[test]
fn a_clashing_name_is_not_usable() {
    let defs = defs(&["get-item", "get_item", "other"]);
    let usable: Vec<bool> = tool_list("mcp_notes", &defs, &[])
        .tools
        .iter()
        .map(|tool| tool.usable)
        .collect();
    assert_eq!(usable, [true, false, true]);
}

#[tokio::test]
async fn urls_may_be_http_or_https_to_any_host_without_credentials() {
    assert_eq!(check_url("example.com/mcp").await, Err(UrlError::NotHttp));
    assert_eq!(
        check_url("ftp://example.com/mcp").await,
        Err(UrlError::NotHttp)
    );
    assert_eq!(
        check_url("https://user:pw@example.com/mcp").await,
        Err(UrlError::Credentials)
    );
    for url in [
        "http://example.com/mcp",
        "https://example.com/mcp",
        "http://127.0.0.1:8080/mcp",
        "https://[::1]:8443/mcp",
        "http://build-box.internal:35000/mcp",
    ] {
        assert!(check_url(url).await.is_ok(), "{url} refused");
    }
}

#[test]
fn only_a_tools_annotations_make_it_a_read_or_a_destroyer() {
    const READS: Option<ServerHint> = Some(ServerHint::ReadOnly);
    const DESTROYS: Option<ServerHint> = Some(ServerHint::Destructive);
    // The tool's name, its readOnlyHint and destructiveHint, and what Thingy takes from them.
    let cases = [
        ("search_pages", Some(true), None, READS),
        ("search_pages", Some(true), Some(false), READS),
        ("delete_page", None, Some(true), DESTROYS),
        ("delete_page", Some(false), Some(true), DESTROYS),
        // A tool said to do both is not trusted to only read.
        ("purge", Some(true), Some(true), DESTROYS),
        ("create_page", Some(false), Some(false), None),
        ("create_page", None, Some(false), None),
        // A name that sounds like a read is not one.
        ("get_page", None, None, None),
        ("list_pages", Some(false), None, None),
    ];

    for (name, read_only_hint, destructive_hint, expected) in cases {
        let def = McpToolDef {
            name: name.to_owned(),
            description: None,
            input_schema: json!({"type": "object"}),
            annotations: McpToolAnnotations {
                read_only_hint,
                destructive_hint,
                // These say nothing of whether the tool writes.
                title: Some("Search pages".to_owned()),
                idempotent_hint: Some(true),
                open_world_hint: Some(false),
            },
        };
        assert_eq!(
            hint_of(&def),
            expected,
            "{name} read_only={read_only_hint:?} destructive={destructive_hint:?}"
        );
    }
}

#[test]
fn every_usable_tool_is_on_however_many_there_are() {
    let names: Vec<String> = (0..100).map(|i| format!("tool_{i}")).collect();
    let defs = defs(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let list = tool_list("mcp_notes", &defs, &["tool_7".to_owned()]);
    assert_eq!(list.tools.iter().filter(|tool| tool.enabled).count(), 99);
    assert!(!list.tools[7].enabled);
    assert_eq!(list.limit, 100);
}

#[test]
fn a_changed_tool_list_is_told_with_the_tools_on_from_now() {
    let before = defs(&["search", "write"]);

    assert_eq!(
        tools_changed(
            "mcp_notes",
            "Notes",
            "search",
            &before,
            &defs(&["write", "search"]),
            &[]
        ),
        None
    );

    let changed = tools_changed(
        "mcp_notes",
        "Notes",
        "search",
        &before,
        &defs(&["find", "write", "delete"]),
        &["delete".to_owned()],
    )
    .unwrap();
    assert_eq!(
        changed,
        "Notes no longer has the tool search. The tool list of Notes changed, and Thingy read it \
         again. Its tools from the next message on: MCP_NOTES_FIND, MCP_NOTES_WRITE."
    );

    let kept = tools_changed(
        "mcp_notes",
        "Notes",
        "search",
        &before,
        &defs(&["search"]),
        &[],
    )
    .unwrap();
    assert!(kept.starts_with("The tool list of Notes changed"), "{kept}");
    assert!(kept.ends_with("MCP_NOTES_SEARCH."), "{kept}");
}

#[test]
fn calls_go_until_the_host_says_it_is_overloaded() {
    let limits = Limits::default();
    let now = Instant::now();

    let permits: Vec<_> = (0..500)
        .map(|_| limits.begin_at("mcp.example", now).expect("no limit"))
        .collect();
    drop(permits);

    limits.record("mcp.example", Outcome::Limited, now);
    assert_eq!(limits.begin_at("mcp.example", now).err(), Some(Paused));
    assert!(limits.begin_at("other.example", now).is_ok());
    assert!(limits.begin_at("mcp.example", now + PAUSE_ON_LIMIT).is_ok());
}

/// A schema of `count` fields, each with `prose` characters of description.
fn wide(count: usize, prose: usize) -> Value {
    let fields: serde_json::Map<String, Value> = (0..count)
        .map(|at| {
            let field = json!({"type": "string", "description": "x".repeat(prose)});
            (format!("field_{at}"), field)
        })
        .collect();
    json!({"type": "object", "properties": fields, "required": ["field_0"]})
}

#[test]
fn a_tool_with_a_large_schema_is_kept() {
    let mut defs = defs(&["small", "large"]);
    defs[1].input_schema = wide(40, 2000);
    assert_eq!(
        enabled_names("mcp_notes", &defs, &[]),
        ["small", "large"],
        "no tool is dropped for its size"
    );
}

#[test]
fn a_schema_that_fits_is_sent_as_it_is() {
    let schema = wide(3, 200);
    assert_eq!(fitted(&schema), schema);
}

#[test]
fn a_large_schema_loses_prose_before_fields() {
    // A field called "description" is a field, not prose.
    let mut schema = wide(30, 1000);
    schema["properties"]["description"] = json!({"type": "string"});
    let short = fitted(&schema);

    assert!(fits(&short));
    assert_eq!(short["properties"].as_object().unwrap().len(), 31);
    assert_eq!(short["required"], json!(["field_0"]));
    assert_eq!(
        short["properties"]["field_1"]["description"],
        "x".repeat(120)
    );
}

#[test]
fn a_schema_large_without_its_prose_keeps_its_top_fields_and_leaves_the_rest_open() {
    let mut schema = wide(3, 10);
    schema["properties"]["body"] = json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {"inner": wide(400, 10), "other": {"$ref": "#/$defs/other"}}
    });
    schema["$defs"] = json!({"other": wide(400, 10)});
    let short = fitted(&schema);

    assert!(fits(&short));
    assert_eq!(short["properties"].as_object().unwrap().len(), 4);
    assert_eq!(short["properties"]["field_0"]["type"], "string");
    let text = short.to_string();
    assert!(!text.contains("$ref"), "no link to a part left out: {text}");
    assert!(!text.contains("additionalProperties"), "{text}");
    assert!(short["description"].as_str().unwrap().contains("Shortened"));
}

#[test]
fn a_schema_with_too_many_fields_keeps_the_required_ones() {
    let short = fitted(&wide(2000, 0));
    assert!(fits(&short));
    assert_eq!(short["properties"], json!({"field_0": {"type": "string"}}));

    let mut all = wide(2000, 0);
    let names: Vec<String> = (0..2000).map(|at| format!("field_{at}")).collect();
    all["required"] = json!(names);
    let open = fitted(&all);
    assert!(fits(&open));
    assert_eq!(open["type"], "object");
}
