use super::validate_https_url;
use crate::apps::permissions::{self, ServerHint, ServerHints, ToolSlug};
use std::collections::HashSet;

#[test]
fn fetch_json_requires_https_urls_only() {
    assert!(validate_https_url("https://api.example.com/data.json").is_ok());
    assert!(validate_https_url("http://api.example.com/data.json").is_err());
    assert!(validate_https_url("file:///etc/passwd").is_err());
    assert!(validate_https_url("not a url").is_err());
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
