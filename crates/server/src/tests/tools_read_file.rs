use super::*;
use crate::{
    store::TestDb,
    tools::devices::{MacAccess, ServerAccess},
};
use tokio_util::sync::CancellationToken;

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
