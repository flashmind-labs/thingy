use super::*;
use crate::{
    store::TestDb,
    tools::{Devices, MacAccess, SendFileTool, ServerAccess},
};
use flashmind::tools::mcp::{McpBlob, McpContent, McpToolCallResult};
use serde_json::json;
use tokio_util::sync::CancellationToken;

/// A 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00,
];

/// An MCP tool that answers with a file, or fails with one.
struct Screenshot {
    fails: bool,
    mime: &'static str,
    data: Vec<u8>,
}

impl Screenshot {
    fn png(fails: bool) -> Self {
        Self {
            fails,
            mime: "image/png",
            data: PNG.to_vec(),
        }
    }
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
        let result = McpToolCallResult {
            content: vec![
                McpContent::Text("The home screen".into()),
                McpContent::Blob(McpBlob {
                    uri: None,
                    mime_type: Some(self.mime.into()),
                    data: STANDARD.encode(&self.data),
                }),
            ],
            is_error: self.fails,
        };
        Ok(tool_result(result, ctx.tool_call_id))
    }
}

fn files(user: &Arc<User>, chat: Uuid) -> ChatFiles {
    ChatFiles {
        user: user.clone(),
        chat,
    }
}

fn sender(user: &Arc<User>, chat: Uuid) -> SendFileTool {
    let devices = Devices {
        server: ServerAccess::Off,
        workspace: std::env::temp_dir(),
        mac_name: None,
        mac: MacAccess::NotConnected,
    };
    SendFileTool::new(user.clone(), chat, Arc::new(devices), None, false)
}

fn kept_id(output: &str) -> Option<String> {
    let (_, rest) = output.split_once("file_id=\"")?;
    Some(rest.split('"').next()?.to_owned())
}

#[tokio::test]
async fn a_picture_an_mcp_tool_returns_is_kept_and_send_file_sends_it() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store, "alice");
    let chat = Uuid::new_v4();
    let cancel = CancellationToken::new();
    let tool = wrap(vec![Arc::new(Screenshot::png(false))], &files(&user, chat)).remove(0);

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

    let attach = sender(&user, chat);
    let args = json!({ "source": { "file_id": id }, "caption": "Your screen" });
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
    let elsewhere = sender(&user, Uuid::new_v4());
    let refused = elsewhere
        .execute(ToolContext::new(
            "send",
            json!({ "source": { "file_id": id } }),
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
        vec![Arc::new(Screenshot::png(true))],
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

/// Runs `tool` wrapped to keep its files, and returns the result with the user it kept them for.
async fn kept_result(tool: Screenshot) -> (ToolResult, Arc<User>, TestDb) {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store, "alice");
    let cancel = CancellationToken::new();
    let tool = wrap(vec![Arc::new(tool)], &files(&user, Uuid::new_v4())).remove(0);

    let result = tool
        .execute(ToolContext::new("call", json!({}), None, &cancel))
        .await
        .unwrap();
    (result, user, db)
}

/// A PNG of noise, which does not compress, `side` pixels square.
fn noisy_png(side: u32) -> Vec<u8> {
    let mut seed = 7u32;
    let picture = image::RgbaImage::from_fn(side, side, |_, _| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        image::Rgba(seed.to_le_bytes())
    });
    let mut png = Vec::new();
    picture
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

#[tokio::test]
async fn a_picture_too_big_for_the_model_is_shrunk_and_kept_whole() {
    let png = noisy_png(800);
    assert!(png.len() > MAX_BLOB_BYTES);

    let (result, user, _db) = kept_result(Screenshot {
        fails: false,
        mime: "image/png",
        data: png.clone(),
    })
    .await;

    assert!(result.is_success(), "{}", result.output());
    let pictures: Vec<_> = result
        .content()
        .iter()
        .filter_map(|part| match part {
            ContentPart::Image { media_type, data } => Some((media_type, data)),
            _ => None,
        })
        .collect();
    assert_eq!(pictures.len(), 1);
    let (mime, data) = pictures[0];
    assert_eq!(mime, "image/jpeg");
    assert!(STANDARD.decode(data).unwrap().len() <= MAX_BLOB_BYTES);

    let output = result.output();
    assert!(output.contains("smaller copy"), "{output}");
    let id = kept_id(&output).expect("the kept file's id");
    let kept = user
        .file_part(&id, 0, png.len() as u64 * 2)
        .await
        .unwrap()
        .expect("its bytes");
    assert_eq!(kept.data, png);
}

#[tokio::test]
async fn a_small_picture_reaches_the_model_untouched() {
    let (result, _user, _db) = kept_result(Screenshot::png(false)).await;

    assert!(result.is_success());
    let data = result.content().iter().find_map(|part| match part {
        ContentPart::Image { media_type, data } if media_type == "image/png" => Some(data),
        _ => None,
    });
    assert_eq!(data, Some(&STANDARD.encode(PNG)));
    assert!(!result.output().contains("smaller copy"));
}

#[tokio::test]
async fn a_document_too_big_for_the_model_is_kept_and_named() {
    let mut pdf = b"%PDF-1.4\n".to_vec();
    pdf.resize(MAX_BLOB_BYTES + 1024, b' ');

    let (result, user, _db) = kept_result(Screenshot {
        fails: false,
        mime: "application/pdf",
        data: pdf.clone(),
    })
    .await;

    assert!(result.is_success(), "{}", result.output());
    assert!(
        result
            .content()
            .iter()
            .all(|part| matches!(part, ContentPart::Text { .. }))
    );
    let output = result.output();
    assert!(output.contains("you do not see it"), "{output}");
    let id = kept_id(&output).expect("the kept file's id");
    let kept = user
        .file_part(&id, 0, pdf.len() as u64 * 2)
        .await
        .unwrap()
        .expect("its bytes");
    assert_eq!(kept.data, pdf);
}
