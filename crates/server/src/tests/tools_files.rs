use super::*;
use flashmind::tools::mcp::McpBlob;
use std::io::Write;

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
    // Apps released before send_file sent pictures show it as a file.
    assert_eq!(shown["file"]["id"], "f1");

    let pdf = attachment(None, loaded("a.pdf", None, b"%PDF-1.7")).unwrap();
    let sent = output(&kept("f2", &pdf), pdf.picture, "");
    assert_eq!(sent["action"], "send_file");
    assert_eq!(sent["file"]["mime"], "application/pdf");
    assert_eq!(sent["file"]["size"], 8);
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

#[test]
fn a_server_path_stays_in_the_workspace() {
    let root = Path::new("/data/workspace");
    let target = |path| server_target(root, path, "statement.pdf");

    assert_eq!(target(None), Ok(root.join("files/statement.pdf")));
    assert_eq!(target(Some("hsbc/")), Ok(root.join("hsbc/statement.pdf")));
    assert_eq!(
        target(Some("hsbc/open.pdf")),
        Ok(root.join("hsbc/open.pdf"))
    );
    assert_eq!(
        target(Some("/data/workspace/a.pdf")),
        Ok(root.join("a.pdf"))
    );

    for outside in [
        "/etc/x",
        "../../etc/x",
        "hsbc/../../x",
        "/data/workspace/../x",
    ] {
        assert!(target(Some(outside)).is_err(), "{outside}");
    }
}

#[tokio::test]
async fn a_file_on_the_server_is_kept_unless_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deep/folder/a.txt");

    write_new(&path, b"old", false).await.unwrap();
    let refused = write_new(&path, b"new", false).await.unwrap_err();
    assert!(refused.contains("already exists"), "{refused}");
    assert_eq!(std::fs::read(&path).unwrap(), b"old");

    write_new(&path, b"new", true).await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
}

#[test]
fn a_pdf_resource_is_read_from_its_file_block() {
    let pdf = b"%PDF-1.7 pass";
    let result = McpToolCallResult {
        content: vec![McpContent::Blob(McpBlob {
            uri: Some("fastmail:blob".into()),
            mime_type: Some("application/pdf".into()),
            data: STANDARD.encode(pdf),
        })],
        is_error: false,
    };
    let found = attachment_in(result).expect("a file");
    assert_eq!(found.data, pdf);
    assert_eq!(found.mime.as_deref(), Some("application/pdf"));
}

#[test]
fn names_lose_folders_and_leading_dots() {
    assert_eq!(clean_name("../../etc/passwd"), "passwd");
    assert_eq!(clean_name(".hidden"), "hidden");
    assert_eq!(clean_name("  "), "file");
    assert_eq!(clean_name("Boarding Pass.pdf"), "Boarding Pass.pdf");
}
