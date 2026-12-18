use super::*;
use crate::{store::TestDb, tools::AttachFileTool};
use flashmind::tools::mcp::{McpBlob, McpContent, McpToolCallResult};
use serde_json::json;
use tokio_util::sync::CancellationToken;

/// A 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00,
];

/// An MCP tool that answers with a screenshot, or fails with one.
struct Screenshot {
    fails: bool,
}

#[async_trait]
impl Tool for Screenshot {
    fn name(&self) -> &str {
        "phone__screenshot"
    }

    fn description(&self) -> &str {
        "Takes a screenshot"
    }

    fn parameters(&self) -> Value {
        json!({ "type": "object" })
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        Ok(McpToolCallResult {
            content: vec![
                McpContent::Text("The home screen".into()),
                McpContent::Blob(McpBlob {
                    uri: None,
                    mime_type: Some("image/png".into()),
                    data: STANDARD.encode(PNG),
                }),
            ],
            is_error: self.fails,
        }
        .into_tool_result(ctx.tool_call_id))
    }
}

fn files(user: &Arc<User>, chat: Uuid) -> ChatFiles {
    ChatFiles {
        user: user.clone(),
        chat,
    }
}

fn kept_id(output: &str) -> Option<String> {
    let (_, rest) = output.split_once("file_id=\"")?;
    Some(rest.split('"').next()?.to_owned())
}

#[tokio::test]
async fn a_picture_an_mcp_tool_returns_is_kept_and_attach_file_sends_it() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store, "alice");
    let chat = Uuid::new_v4();
    let cancel = CancellationToken::new();
    let tool = wrap(
        vec![Arc::new(Screenshot { fails: false })],
        &files(&user, chat),
    )
    .remove(0);

    let result = tool
        .execute(ToolContext::new("call", json!({}), None, &cancel))
        .await
        .unwrap();
    assert!(result.is_success());
    // The model still gets the picture itself.
    assert!(
        result
            .content()
            .iter()
            .any(|part| matches!(part, ContentPart::Image { .. }))
    );
    let output = result.output();
    assert!(output.contains("The home screen"), "{output}");
    let id = kept_id(&output).expect("the kept file's id");
    let part = user
        .file_part(&id, 0, 1024)
        .await
        .unwrap()
        .expect("its bytes");
    assert_eq!(part.data, PNG);

    let attach = AttachFileTool {
        user: user.clone(),
        session_id: chat,
        desktop: None,
    };
    let args = json!({ "file_id": id, "caption": "Your screen" });
    let sent = attach
        .execute(ToolContext::new("send", args, None, &cancel))
        .await
        .unwrap();
    assert!(sent.is_success(), "{}", sent.output());
    let sent: Value = serde_json::from_str(&sent.output()).unwrap();
    assert_eq!(sent["action"], "send_image");
    assert_eq!(sent["images"][0]["file"]["id"], id.as_str());
    assert_eq!(sent["images"][0]["file"]["mime"], "image/png");
    assert_eq!(sent["images"][0]["file"]["size"], PNG.len());
    assert_eq!(sent["images"][0]["caption"], "Your screen");

    // Another chat cannot send it.
    let elsewhere = AttachFileTool {
        user: user.clone(),
        session_id: Uuid::new_v4(),
        desktop: None,
    };
    let refused = elsewhere
        .execute(ToolContext::new(
            "send",
            json!({ "file_id": id }),
            None,
            &cancel,
        ))
        .await
        .unwrap();
    assert!(!refused.is_success());
}

#[tokio::test]
async fn a_failed_call_keeps_nothing() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store, "alice");
    let cancel = CancellationToken::new();
    let tool = wrap(
        vec![Arc::new(Screenshot { fails: true })],
        &files(&user, Uuid::new_v4()),
    )
    .remove(0);

    let result = tool
        .execute(ToolContext::new("call", json!({}), None, &cancel))
        .await
        .unwrap();
    assert!(!result.is_success());
    assert_eq!(kept_id(&result.output()), None);
}
