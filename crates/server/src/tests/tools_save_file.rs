use super::*;
use crate::{apps::permissions::lookup, store::TestDb};
use tokio_util::sync::CancellationToken;

fn shown(card: &Approval) -> Vec<(&str, &str)> {
    card.fields
        .iter()
        .map(|field| (field.label.as_str(), field.value.as_str()))
        .collect()
}

#[test]
fn takes_a_mac_path_and_exactly_one_source() {
    fn call(args: &Value) -> Result<(Source<'_>, bool), &'static str> {
        Call::try_from(args).map(|call| (call.source, call.overwrite))
    }
    let to = "~/Documents/a.pdf";

    assert_eq!(
        call(&json!({ "path": to, "file_id": "f1" })),
        Ok((Source::Kept("f1"), false))
    );
    assert_eq!(
        call(&json!({ "path": to, "data_base64": "aGk=", "overwrite": true })),
        Ok((
            Source::Here(Here::Base64 {
                data: "aGk=",
                mime: None
            }),
            true
        ))
    );
    assert_eq!(
        call(&json!({ "path": to, "url": "https://files.example/a.pdf" })),
        Ok((
            Source::Here(Here::Url("https://files.example/a.pdf")),
            false
        ))
    );
    assert_eq!(
        call(&json!({ "path": to, "server_path": "/srv/a.pdf" })),
        Ok((Source::Here(Here::Path(Path::new("/srv/a.pdf"))), false))
    );

    for bad in [
        json!({ "file_id": "f1" }),
        json!({ "path": "a.pdf", "file_id": "f1" }),
        json!({ "path": to }),
        json!({ "path": to, "file_id": "f1", "url": "https://files.example/a.pdf" }),
        json!({ "path": to, "server_path": "srv/a.pdf" }),
    ] {
        assert!(Call::try_from(&bad).is_err(), "{bad}");
    }
}

#[test]
fn the_card_says_what_is_saved_where_and_what_it_replaces() {
    let args = json!({ "path": "~/Documents/HSBC/2026-11.pdf", "file_id": "f1" });
    let card = Call::try_from(&args).unwrap().card();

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

    let args =
        json!({ "path": "/tmp/a.pdf", "url": "https://files.example/a.pdf", "overwrite": true });
    let card = Call::try_from(&args).unwrap().card();
    assert_eq!(
        shown(&card)[2..],
        [
            ("From", "https://files.example/a.pdf"),
            ("Replaces", "The file there, if there is one"),
        ]
    );
}

/// Always or a turn's Mac allow must never cover a save: it is outside the
/// rules, so an answer saves nothing for it.
#[test]
fn saves_are_not_under_the_rules() {
    assert!(lookup(NAME).is_none());
}

async fn tool(mac: MacAccess) -> (TestDb, SaveFileTool) {
    let db = TestDb::new().await.unwrap();
    let tool = SaveFileTool {
        user: User::for_test(db.store().await.unwrap(), "alice"),
        session_id: Uuid::new_v4(),
        mac,
        approved: Some("save".to_owned()),
    };
    (db, tool)
}

async fn save(tool: &SaveFileTool) -> ToolResult {
    let cancel = CancellationToken::new();
    let args = json!({ "path": "~/Documents/a.txt", "data_base64": "aGk=" });
    tool.execute(ToolContext::new("save", args, None, &cancel))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_turn_on_untrusted_text_never_saves() {
    let (_db, tool) = tool(MacAccess::Untrusted).await;

    let saved = save(&tool).await;
    assert!(!saved.is_success() && !saved.is_interrupt());
    assert!(
        saved.output().contains("incoming text"),
        "{}",
        saved.output()
    );
}

#[tokio::test]
async fn without_a_connected_mac_or_kept_to_reading_it_says_why() {
    let (_db, tool) = tool(MacAccess::NotConnected).await;
    let saved = save(&tool).await;
    assert!(!saved.is_success() && !saved.is_interrupt());
    assert!(
        saved.output().contains("not connected"),
        "{}",
        saved.output()
    );

    let (_db, tool) = self::tool(MacAccess::ReadOnly).await;
    let saved = save(&tool).await;
    assert!(!saved.is_success() && !saved.is_interrupt());
    assert!(saved.output().contains("reading"), "{}", saved.output());
}

#[test]
fn a_pull_takes_exactly_one_source() {
    assert_eq!(
        pull(&json!({ "mac_path": "~/Downloads/a.pdf" })),
        Ok(Pull::Mac(Path::new("~/Downloads/a.pdf")))
    );
    assert_eq!(pull(&json!({ "file_id": "f1" })), Ok(Pull::Kept("f1")));
    assert_eq!(
        pull(&json!({ "url": "https://files.example/a.pdf" })),
        Ok(Pull::Here(Here::Url("https://files.example/a.pdf")))
    );
    assert!(pull(&json!({})).is_err());
    assert!(pull(&json!({ "mac_path": "~/a", "file_id": "f1" })).is_err());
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

#[tokio::test]
async fn a_kept_file_is_pulled_onto_the_server() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let chat = Uuid::new_v4();
    let id = user
        .save_file(chat, "statement.pdf", "application/pdf", b"%PDF-locked")
        .await
        .unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let tool = ServerSaveFileTool {
        user,
        session_id: chat,
        desktop: None,
        workspace: workspace.path().to_owned(),
    };
    let cancel = CancellationToken::new();
    let run = |args: Value| {
        let tool = &tool;
        let cancel = &cancel;
        async move {
            tool.execute(ToolContext::new("pull", args, None, cancel))
                .await
                .unwrap()
        }
    };

    let saved = run(json!({ "file_id": id })).await;
    assert!(saved.is_success(), "{}", saved.output());
    let path = workspace.path().join("files/statement.pdf");
    assert!(
        saved.output().contains(&path.display().to_string()),
        "{}",
        saved.output()
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-locked");

    let again = run(json!({ "file_id": id })).await;
    assert!(!again.is_success());

    let mac = run(json!({ "mac_path": "~/a.pdf" })).await;
    assert!(!mac.is_success());
    assert!(mac.output().contains("not connected"), "{}", mac.output());
}
