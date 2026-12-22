use super::*;
use crate::store::{Store, TestDb};
use tokio_util::sync::CancellationToken;

fn query(name: &str) -> DashboardQuery {
    DashboardQuery {
        name: name.to_owned(),
        tool: "list_places".to_owned(),
        arguments: serde_json::Map::new(),
    }
}

#[test]
fn each_query_needs_a_name_of_its_own() {
    assert_eq!(check_names(&[query("inbox"), query("places")]), Ok(()));
    assert!(check_names(&[query(" ")]).is_err());
    assert!(
        check_names(&[query("inbox"), query("inbox")])
            .unwrap_err()
            .contains("inbox")
    );
}

#[test]
fn a_save_refuses_fields_and_formats_it_does_not_know() {
    let parse = |value: Value| serde_json::from_value::<SaveArgs>(value);

    assert!(parse(json!({ "title": "T", "format": "html", "source": "<p>" })).is_ok());
    assert!(parse(json!({ "title": "T", "format": "pdf" })).is_err());
    assert!(parse(json!({ "title": "T", "folder": "/etc" })).is_err());
    assert!(
        parse(json!({ "title": "T", "queries": [{ "name": "a", "tool": "b", "url": "c" }] }))
            .is_err()
    );
}

async fn member(store: &Store, id: &str) -> Arc<User> {
    sqlx::query("INSERT INTO users (id, name, external_id) VALUES ($1, $1, $1)")
        .bind(id)
        .execute(store.pool())
        .await
        .unwrap();
    User::for_test(store.clone(), id)
}

async fn save(user: &Arc<User>, pages: bool, args: Value) -> ToolResult {
    let tool = SaveDashboardTool {
        user: user.clone(),
        chat: None,
        pages,
    };
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call", args, None, &cancel))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_page_is_saved_with_the_queries_it_declares() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("test store");
    let dir = tempfile::tempdir().unwrap();
    store.keep_dashboards_in(dir.path()).await.unwrap();
    let user = member(&store, "u-dash-tool").await;
    let page = |queries: Value| json!({ "title": "Sales", "format": "html", "source": "<p>hi", "queries": queries });

    let unknown = save(
        &user,
        true,
        page(json!([{ "name": "mail", "tool": "GMAIL_SEND_EMAIL" }])),
    )
    .await;
    assert!(!unknown.is_success(), "{}", unknown.output());
    assert!(user.list_dashboards().await.unwrap().is_empty());

    let saved = save(
        &user,
        true,
        page(json!([{ "name": "routines", "tool": "list_routines" }])),
    )
    .await;
    assert!(saved.is_success(), "{}", saved.output());
    let row = user.list_dashboards().await.unwrap().remove(0);
    assert_eq!(row.queries.len(), 1);
    assert!(
        saved
            .output()
            .contains(&row.folder.unwrap().display().to_string())
    );

    let openui = json!({ "title": "T", "source": "root = Stack([])", "queries": [{ "name": "a", "tool": "list_places" }] });
    assert!(!save(&user, true, openui).await.is_success());
}

#[tokio::test]
async fn a_turn_on_incoming_text_never_saves_a_page() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("test store");
    let dir = tempfile::tempdir().unwrap();
    store.keep_dashboards_in(dir.path()).await.unwrap();
    let user = member(&store, "u-dash-untrusted").await;
    let page = json!({ "title": "Sales", "format": "html", "source": "<p>hi" });

    let refused = save(&user, false, page.clone()).await;
    assert!(refused.output().contains("incoming text"));
    assert!(user.list_dashboards().await.unwrap().is_empty());

    // Nor does it change one the user has, by leaving the format out.
    assert!(save(&user, true, page).await.is_success());
    let id = user.list_dashboards().await.unwrap().remove(0).id;
    let change = json!({ "id": id, "title": "Sales", "source": "<p>changed" });
    assert!(!save(&user, false, change).await.is_success());

    let openui = json!({ "title": "T", "source": "root = Stack([Heading(\"Hi\")])" });
    assert!(save(&user, false, openui).await.is_success());
}
