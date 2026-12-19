use super::*;
use crate::store::TestDb;
use flashmind::types::tool::ToolContext;
use std::io::Write;
use tokio_util::sync::CancellationToken;

/// A 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00,
];

fn loaded(name: &str, mime: Option<&str>, data: &[u8]) -> Loaded {
    Loaded {
        name: name.to_owned(),
        mime: mime.map(str::to_owned),
        data: data.to_vec(),
    }
}

#[test]
fn takes_exactly_one_source_and_an_absolute_path() {
    assert_eq!(
        source(&json!({ "path": "/srv/qr.png" })),
        Ok(Source::Here(Here::Path(Path::new("/srv/qr.png"))))
    );
    assert_eq!(
        source(&json!({ "url": "https://files.example/a.zip" })),
        Ok(Source::Here(Here::Url("https://files.example/a.zip")))
    );
    assert!(source(&json!({ "path": "qr.png" })).is_err());
    assert_eq!(source(&json!({ "file_id": "f1" })), Ok(Source::Kept("f1")));
    assert_eq!(
        source(&json!({ "mac_path": "~/a.pdf" })),
        Ok(Source::Mac(Path::new("~/a.pdf")))
    );
    assert_eq!(
        source(&json!({ "data_base64": "aGk=", "mime": "text/plain" })),
        Ok(Source::Here(Here::Base64 {
            data: "aGk=",
            mime: Some("text/plain")
        }))
    );
    assert!(source(&json!({})).is_err());
    assert!(source(&json!({ "url": "https://files.example/a.png", "file_id": "f1" })).is_err());
    assert!(source(&json!({ "path": "/a.png", "url": "https://files.example/a.png" })).is_err());
}

#[test]
fn a_picture_is_known_by_its_bytes() {
    let png = attachment(None, loaded("qr.jpg", Some("image/jpeg"), PNG)).unwrap();
    assert!(png.picture);
    assert_eq!(png.mime, "image/png");
    assert_eq!(png.name, "qr.png");
    let unnamed = attachment(None, loaded("", None, PNG)).unwrap();
    assert_eq!(unnamed.name, "image.png");
}

#[test]
fn other_files_keep_their_type_and_never_claim_a_picture() {
    let zip = attachment(Some("backup.zip"), loaded("dl", None, b"PK\x03\x04")).unwrap();
    assert!(!zip.picture);
    assert_eq!(zip.name, "backup.zip");
    assert_eq!(zip.mime, "application/zip");

    let csv = attachment(
        None,
        loaded("a.csv", Some("text/csv; charset=utf-8"), b"a,b"),
    )
    .unwrap();
    assert_eq!(csv.mime, "text/csv");

    let fake = attachment(None, loaded("notes.png", None, b"not a picture")).unwrap();
    assert!(!fake.picture);
    assert_eq!(fake.mime, "application/octet-stream");

    assert!(attachment(None, loaded("empty.txt", None, b"")).is_err());
}

fn kept(id: &str, attachment: &Attachment) -> FileRef {
    FileRef {
        id: id.to_owned(),
        name: attachment.name.clone(),
        mime: attachment.mime.clone(),
        size: attachment.data.len() as u64,
    }
}

#[test]
fn pictures_and_files_come_back_in_the_shapes_the_apps_draw() {
    let png = attachment(None, loaded("qr.png", None, PNG)).unwrap();
    let shown = output(&kept("f1", &png), png.picture, "Scan to log in");
    assert_eq!(shown["action"], "send_image");
    assert_eq!(shown["images"][0]["file"]["id"], "f1");
    assert_eq!(shown["images"][0]["caption"], "Scan to log in");

    let pdf = attachment(None, loaded("a.pdf", None, b"%PDF-1.7")).unwrap();
    let sent = output(&kept("f2", &pdf), pdf.picture, "");
    assert_eq!(sent["action"], "send_file");
    assert_eq!(sent["file"]["mime"], "application/pdf");
    assert_eq!(sent["file"]["size"], 8);
}

#[test]
fn the_running_line_names_the_file_for_older_apps() {
    let name = |args: Value| shown_name(&args);
    assert_eq!(
        name(json!({ "path": "/tmp/out/qr.png" })).as_deref(),
        Some("qr.png")
    );
    assert_eq!(
        name(json!({ "url": "https://files.example/app.apk?token=x" })).as_deref(),
        Some("app.apk")
    );
    assert_eq!(
        name(json!({ "path": "/a/b.bin", "name": "Report.pdf" })).as_deref(),
        Some("Report.pdf")
    );
    assert_eq!(name(json!({})), None);
}

#[tokio::test]
async fn reads_a_file_on_the_server() {
    let mut file = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
    file.write_all(PNG).unwrap();
    let read = load(Here::Path(file.path())).await.expect("the file");
    assert_eq!(read.data, PNG);

    let dir = tempfile::tempdir().unwrap();
    assert!(load(Here::Path(dir.path())).await.is_err());
    assert!(
        load(Here::Path(&dir.path().join("missing.png")))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn refuses_private_urls() {
    for url in ["http://127.0.0.1/a.png", "file:///etc/passwd"] {
        assert!(load(Here::Url(url)).await.is_err(), "{url}");
    }
}

#[tokio::test]
async fn keeps_the_file_with_the_chat() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store, "alice");
    let tool = AttachFileTool {
        user: user.clone(),
        session_id: Uuid::new_v4(),
        desktop: None,
    };
    let cancel = CancellationToken::new();
    let mut file = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
    file.write_all(PNG).unwrap();
    let args = json!({ "path": file.path(), "caption": "Scan to log in" });

    let result = tool
        .execute(ToolContext::new("call", args, None, &cancel))
        .await
        .unwrap();
    assert!(result.is_success(), "{}", result.output());

    let output: Value = serde_json::from_str(&result.output()).unwrap();
    let id = output["images"][0]["file"]["id"].as_str().unwrap();
    let part = user
        .file_part(id, 0, 1024)
        .await
        .unwrap()
        .expect("its bytes");
    assert_eq!(part.data, PNG);
}

async fn send(tool: &AttachFileTool, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call", args, None, &cancel))
        .await
        .unwrap()
}

#[tokio::test]
async fn sends_base64_and_a_data_url() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let tool = AttachFileTool {
        user: user.clone(),
        session_id: Uuid::new_v4(),
        desktop: None,
    };

    let encoded = STANDARD.encode(PNG);
    let sent = send(&tool, json!({ "data_base64": encoded, "name": "chart" })).await;
    assert!(sent.is_success(), "{}", sent.output());
    let sent: Value = serde_json::from_str(&sent.output()).unwrap();
    assert_eq!(sent["action"], "send_image");
    assert_eq!(sent["images"][0]["file"]["name"], "chart.png");
    let id = sent["images"][0]["file"]["id"].as_str().unwrap();
    let part = user
        .file_part(id, 0, 1024)
        .await
        .unwrap()
        .expect("its bytes");
    assert_eq!(part.data, PNG);

    let url = format!("data:text/csv;base64,{}", STANDARD.encode("a,b\n1,2"));
    let sent = send(&tool, json!({ "data_base64": url, "name": "sums.csv" })).await;
    let sent: Value = serde_json::from_str(&sent.output()).unwrap();
    assert_eq!(sent["action"], "send_file");
    assert_eq!(sent["file"]["mime"], "text/csv");

    let bad = send(&tool, json!({ "data_base64": "not base64!" })).await;
    assert!(!bad.is_success());
}

#[tokio::test]
async fn a_mac_file_without_a_connected_mac_fails_plainly() {
    let db = TestDb::new().await.unwrap();
    let tool = AttachFileTool {
        user: User::for_test(db.store().await.unwrap(), "alice"),
        session_id: Uuid::new_v4(),
        desktop: None,
    };

    let sent = send(&tool, json!({ "mac_path": "~/Desktop/a.png" })).await;
    assert!(!sent.is_success());
    assert!(sent.output().contains("not connected"), "{}", sent.output());
}

#[test]
fn a_kept_file_named_by_an_id_gets_the_extension_of_its_type() {
    let pdf = attachment(
        None,
        Loaded {
            name: "Gf877ac5abe83".to_owned(),
            mime: Some("application/pdf".to_owned()),
            data: b"%PDF-1.7 body".to_vec(),
        },
    )
    .expect("a PDF");
    assert_eq!(pdf.name, "Gf877ac5abe83.pdf");
    assert_eq!(
        with_extension("May statement.pdf".to_owned(), "application/pdf"),
        "May statement.pdf"
    );
    assert_eq!(
        with_extension("notes".to_owned(), "text/plain"),
        "notes.txt"
    );
}
