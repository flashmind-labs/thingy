use super::{
    FetchJsonArgs, StockQuoteArgs, decode_tool_output, parse_arguments, serialize_bounded,
    validate_https_url,
};
use crate::{
    apps::permissions::{self, ServerHint, ServerHints, ToolSlug},
    protocol::ChartRange,
};
use serde_json::json;
use std::collections::HashSet;

#[test]
fn parse_arguments_defaults_empty_to_object_and_rejects_non_objects() {
    assert_eq!(parse_arguments("").unwrap(), json!({}));
    assert_eq!(parse_arguments("  \n ").unwrap(), json!({}));
    assert_eq!(
        parse_arguments(r#"{"symbol":"AAPL"}"#).unwrap(),
        json!({ "symbol": "AAPL" })
    );
    assert!(parse_arguments("[1, 2, 3]").is_err());
    assert!(parse_arguments(r#""text""#).is_err());
    assert!(parse_arguments("{broken").is_err());
}

#[test]
fn fetch_json_requires_https_urls_only() {
    assert!(validate_https_url("https://api.example.com/data.json").is_ok());
    assert!(validate_https_url("http://api.example.com/data.json").is_err());
    assert!(validate_https_url("file:///etc/passwd").is_err());
    assert!(validate_https_url("not a url").is_err());
}

#[test]
fn builtin_argument_schemas_reject_unknown_fields() {
    let ok_fetch: FetchJsonArgs =
        serde_json::from_value(json!({ "url": "https://api.example.com/x.json" })).unwrap();
    assert_eq!(ok_fetch.url, "https://api.example.com/x.json");
    assert!(
        serde_json::from_value::<FetchJsonArgs>(json!({
            "url": "https://api.example.com/x.json",
            "headers": { "Authorization": "Bearer secret" }
        }))
        .is_err()
    );

    let ok_stock: StockQuoteArgs =
        serde_json::from_value(json!({ "symbol": "AAPL", "range": "1mo" })).unwrap();
    assert_eq!(ok_stock.symbol, "AAPL");
    assert_eq!(ok_stock.range, Some(ChartRange::Month));
    assert!(
        serde_json::from_value::<StockQuoteArgs>(json!({
            "symbol": "AAPL",
            "range": "invalid"
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<StockQuoteArgs>(json!({
            "symbol": "AAPL",
            "extra": true
        }))
        .is_err()
    );
}

#[test]
fn strictly_read_only_gate_allows_reads_and_blocks_writes_and_unknowns() {
    let hinted = HashSet::new();
    let mut said = ServerHints::new();

    // Catalog read-only tools are allowed.
    assert!(permissions::is_strictly_read_only(
        "GMAIL_FETCH_EMAILS",
        &hinted,
        &said
    ));
    assert!(permissions::is_strictly_read_only(
        "FASTMAIL_SEARCH_EMAIL",
        &hinted,
        &said
    ));

    // Catalog acting, conditional (WhenMoving), and unlisted tools are blocked.
    assert!(!permissions::is_strictly_read_only(
        "GMAIL_SEND_EMAIL",
        &hinted,
        &said
    ));
    assert!(!permissions::is_strictly_read_only(
        "FASTMAIL_SEND_EMAIL",
        &hinted,
        &said
    ));
    assert!(!permissions::is_strictly_read_only(
        "FASTMAIL_UPDATE_EMAIL",
        &hinted,
        &said
    ));
    assert!(!permissions::is_strictly_read_only(
        "FASTMAIL_LIST_EMAILS",
        &hinted,
        &said
    ));

    // Unknown and Mac tools are blocked.
    assert!(!permissions::is_strictly_read_only(
        "UNKNOWN_CUSTOM_TOOL",
        &hinted,
        &said
    ));
    assert!(!permissions::is_strictly_read_only(
        "RUN_COMMAND",
        &hinted,
        &said
    ));

    // Custom MCP tools are blocked unless explicitly marked ReadOnly by the server.
    assert!(!permissions::is_strictly_read_only(
        "mcp_notes_list",
        &hinted,
        &said
    ));
    said.insert(ToolSlug::new("mcp_notes_list"), ServerHint::ReadOnly);
    assert!(permissions::is_strictly_read_only(
        "mcp_notes_list",
        &hinted,
        &said
    ));

    said.insert(ToolSlug::new("mcp_notes_delete"), ServerHint::Destructive);
    assert!(!permissions::is_strictly_read_only(
        "mcp_notes_delete",
        &hinted,
        &said
    ));
}

#[test]
fn decode_tool_output_parses_json_or_wraps_plain_text() {
    assert_eq!(
        decode_tool_output(r#"{"rows":[1,2]}"#),
        json!({ "rows": [1, 2] })
    );
    assert_eq!(
        decode_tool_output("plain text"),
        json!({ "text": "plain text" })
    );
}

#[test]
fn serialize_bounded_rejects_oversized_payloads() {
    assert!(serialize_bounded(&json!({ "ok": true })).is_ok());
    let big = "a".repeat(600 * 1024);
    assert!(serialize_bounded(&json!({ "blob": big })).is_err());
}
