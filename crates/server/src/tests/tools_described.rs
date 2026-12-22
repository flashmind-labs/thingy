use super::js_tool;
use flashmind::types::tool::ToolContext;
use serde_json::json;
use tokio_util::sync::CancellationToken;

async fn run(code: &str) -> flashmind::types::tool::ToolResult {
    let cancel = CancellationToken::new();

    js_tool()
        .execute(ToolContext::new(
            "call",
            json!({ "code": code }),
            None,
            &cancel,
        ))
        .await
        .expect("the script ran")
}

#[tokio::test]
async fn js_reaches_no_tool() {
    let result = run("const r = await tools.get_time(); return r.ok + ' ' + r.output;").await;

    assert!(result.output().contains("false"), "{}", result.output());
    assert!(
        result.output().contains("Unknown tool"),
        "{}",
        result.output()
    );
    assert!(
        run("return listTools().length;")
            .await
            .output()
            .contains('0')
    );
}
