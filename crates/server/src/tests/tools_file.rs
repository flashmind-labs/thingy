use super::*;
use crate::{
    apps::permissions::lookup,
    store::TestDb,
    tools::devices::{MacAccess, ServerAccess},
};
use std::io::Write;
use tokio_util::sync::CancellationToken;

/// A 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00,
];

fn shown(card: &Approval) -> Vec<(&str, &str)> {
    card.fields
        .iter()
        .map(|field| (field.label.as_str(), field.value.as_str()))
        .collect()
}

#[test]
fn the_card_says_what_is_saved_where_and_what_it_replaces() {
    let path = Path::new("~/Documents/HSBC/2026-11.pdf");
    let card = card(Source::Kept("f1"), path, false);

    assert_eq!(card.app, APP_NAME);
    assert_eq!(card.action, ACTION);
    assert_eq!(
        shown(&card),
        [
            ("Save", "2026-11.pdf"),
            ("To", "~/Documents/HSBC/2026-11.pdf"),
            ("From", "A file in this chat"),
        ]
    );

    let card = self::card(
        Source::Here(Here::Url("https://files.example/a.pdf")),
        Path::new("/tmp/a.pdf"),
        true,
    );
    assert_eq!(
        shown(&card)[2..],
        [
            ("From", "files.example/a.pdf"),
            ("Replaces", "The file there, if there is one"),
        ]
    );

    // A presigned link shows neither its signature nor its full host.
    let url = "https://temp.0123456789abcdef.r2.cloudflarestorage.com/bucket/2026/zk5l3vc9otm3.pdf\
               ?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=KEY%2F20261220\
               &X-Amz-Signature=abc123";
    let card = self::card(
        Source::Here(Here::Url(url)),
        Path::new("~/Documents/Legal/2969-26.pdf"),
        false,
    );
    assert_eq!(
        shown(&card)[2],
        ("From", "temp.….r2.cloudflarestorage.com/…/zk5l3vc9otm3.pdf")
    );
}

/// A save on the Mac is not an app tool the guard wraps; answers about it are kept under the
/// Mac's own save action instead (see the permissions tests).
#[test]
fn sends_and_saves_are_not_under_the_rules() {
    for tool in [NAME, "mac_save_file", "server_save_file"] {
        assert!(lookup(tool).is_none(), "{tool} is under the rules");
    }
}

struct Fixture {
    _db: TestDb,
    user: Arc<User>,
    chat: Uuid,
    workspace: tempfile::TempDir,
}

async fn fixture() -> Fixture {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    Fixture {
        _db: db,
        user,
        chat: Uuid::new_v4(),
        workspace: tempfile::tempdir().unwrap(),
    }
}

impl Fixture {
    fn tool(&self, server: ServerAccess, mac: MacAccess) -> SendFileTool {
        let devices = Devices {
            server,
            workspace: self.workspace.path().to_owned(),
            mac_name: Some("Sam's Mac".to_owned()),
            mac,
        };
        SendFileTool::new(
            self.user.clone(),
            self.chat,
            Arc::new(devices),
            Some("call".to_owned()),
            false,
        )
    }
}

async fn send(tool: &SendFileTool, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call", args, None, &cancel))
        .await
        .unwrap()
}

#[tokio::test]
async fn sends_a_file_on_the_server_to_the_user() {
    let fixture = fixture().await;
    let tool = fixture.tool(ServerAccess::Runs, MacAccess::NotConnected);
    let mut file = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
    file.write_all(PNG).unwrap();

    let result = send(
        &tool,
        json!({ "source": { "path": file.path() }, "caption": "Scan to log in" }),
    )
    .await;
    assert!(result.is_success(), "{}", result.output());

    let output: Value = serde_json::from_str(&result.output()).unwrap();
    assert_eq!(output["action"], "send_image");
    let id = output["images"][0]["file"]["id"].as_str().unwrap();
    assert_eq!(output["file"]["id"], id);
    let part = fixture
        .user
        .file_part(id, 0, 1024)
        .await
        .unwrap()
        .expect("its bytes");
    assert_eq!(part.data, PNG);

    // A relative path is in the workspace.
    std::fs::write(fixture.workspace.path().join("out.csv"), "a,b").unwrap();
    let relative = send(&tool, json!({ "source": { "path": "out.csv" } })).await;
    assert!(relative.is_success(), "{}", relative.output());
}

#[tokio::test]
async fn saves_on_the_server_inside_the_workspace_without_asking() {
    let fixture = fixture().await;
    let tool = fixture.tool(ServerAccess::Runs, MacAccess::NotConnected);
    let id = fixture
        .user
        .save_file(
            fixture.chat,
            "statement.pdf",
            "application/pdf",
            b"%PDF-locked",
        )
        .await
        .unwrap();
    let args = json!({ "source": { "file_id": id }, "to": {} });

    let saved = send(&tool, args.clone()).await;
    assert!(saved.is_success(), "{}", saved.output());
    let path = fixture.workspace.path().join("files/statement.pdf");
    assert!(
        saved.output().contains(&path.display().to_string()),
        "{}",
        saved.output()
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-locked");

    let again = send(&tool, args).await;
    assert!(!again.is_success());

    let outside = send(
        &tool,
        json!({ "source": { "file_id": id }, "to": { "path": "../../etc/x" } }),
    )
    .await;
    assert!(!outside.is_success());
}

#[tokio::test]
async fn a_turn_on_untrusted_text_saves_nowhere() {
    let fixture = fixture().await;
    let tool = fixture.tool(ServerAccess::Untrusted, MacAccess::Untrusted);

    let saved = send(
        &tool,
        json!({ "source": { "data_base64": "aGk=" }, "to": { "path": "a.txt" } }),
    )
    .await;
    assert!(!saved.is_success() && !saved.is_interrupt());
    assert!(
        saved.output().contains("incoming text"),
        "{}",
        saved.output()
    );
}
