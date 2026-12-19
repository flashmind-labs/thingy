use super::*;
use crate::{
    apps::permissions::lookup,
    store::TestDb,
    tools::devices::{MacAccess, ServerAccess},
};
use tokio_util::sync::CancellationToken;

fn loaded(data: &[u8]) -> Loaded {
    Loaded {
        name: "a".to_owned(),
        mime: None,
        data: data.to_vec(),
    }
}

#[test]
fn text_is_utf8_without_nul_bytes() {
    assert_eq!(readable(&loaded(b"hello\n")), Some("hello\n"));
    assert_eq!(readable(&loaded(b"%PDF\0\x01")), None);
    assert_eq!(readable(&loaded(&[0xff, 0xfe])), None);
}

#[test]
fn a_long_text_keeps_its_start_and_says_so() {
    let long = "a".repeat(MAX_TEXT_CHARS + 10);
    let shown = shown_text(&long);
    assert!(shown.starts_with(&"a".repeat(MAX_TEXT_CHARS)));
    assert!(shown.contains(&format!("of {} characters", MAX_TEXT_CHARS + 10)));
    assert_eq!(shown_text("short"), "short");
}

#[test]
fn reads_are_not_under_the_rules() {
    assert!(lookup(NAME).is_none());
}

async fn read(tool: &ReadFileTool, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("read", args, None, &cancel))
        .await
        .unwrap()
}

#[tokio::test]
async fn reads_text_on_the_server_and_keeps_anything_else() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let workspace = tempfile::tempdir().unwrap();
    std::fs::write(workspace.path().join("notes.txt"), "milk, eggs").unwrap();
    std::fs::write(workspace.path().join("a.pdf"), b"%PDF-1.7\0body").unwrap();
    let devices = Devices {
        server: ServerAccess::Runs,
        workspace: workspace.path().to_owned(),
        mac_name: None,
        mac: MacAccess::FilesOff,
    };
    let tool = ReadFileTool::new(user.clone(), Uuid::new_v4(), Arc::new(devices));

    let text = read(&tool, json!({ "path": "notes.txt" })).await;
    assert!(text.is_success(), "{}", text.output());
    assert_eq!(text.output(), "milk, eggs");

    let absolute = workspace.path().join("notes.txt");
    let text = read(&tool, json!({ "path": absolute })).await;
    assert_eq!(text.output(), "milk, eggs");

    let pdf = read(&tool, json!({ "path": "a.pdf" })).await;
    assert!(pdf.is_success(), "{}", pdf.output());
    assert!(pdf.output().contains("kept as file"), "{}", pdf.output());

    let missing = read(&tool, json!({ "path": "gone.txt" })).await;
    assert!(!missing.is_success());

    let mac = read(&tool, json!({ "path": "~/a.txt", "device": "mac" })).await;
    assert!(!mac.is_success());
    assert!(mac.output().contains("the Mac"), "{}", mac.output());
}
