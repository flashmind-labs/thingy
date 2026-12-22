use super::*;
use crate::store::TestDb;
use serde_json::json;
use tokio::fs;

const BOARD: &str = "root = Stack([Heading(\"One\")])";
const EDITED: &str = "root = Stack([Heading(\"Two\")])";

async fn user(store: &Store, id: &str) -> UserKey {
    let user = UserKey::for_test(id);
    sqlx::query("INSERT INTO users (id, name, external_id) VALUES ($1, $1, $1)")
        .bind(user.as_ref())
        .execute(&store.pool)
        .await
        .unwrap();
    user
}

fn board<'a>(source: &'a str) -> SaveDashboard<'a> {
    SaveDashboard {
        title: "Board",
        source: Some(source),
        ..SaveDashboard::default()
    }
}

fn page<'a>(source: &'a str) -> SaveDashboard<'a> {
    SaveDashboard {
        format: Some(DashboardFormat::Html),
        ..board(source)
    }
}

#[test]
fn only_openui_that_draws_is_valid() {
    let valid = [
        "root = Stack([head, map])",
        "$picked = \"a1\"",
        "head = Heading(\"Auctions\", \"Selected: \" + $picked)",
        "map = Map([Pin(\"Albatera\", 38.179, -0.869, \"84k EUR\", \"warn\", \"a1\")], $picked, \"Costa Blanca\")",
    ]
    .join("\n");
    assert_eq!(check_openui(&valid), Ok(()));

    for (source, says) in [
        ("   ", "empty"),
        ("root = Stack([Widget(\"x\")])", "Widget"),
        ("root = Stack([missing])", "missing"),
        ("root = Stack([Heading(\"unterminated", "incomplete"),
    ] {
        assert!(check_openui(source).unwrap_err().contains(says), "{source}");
    }
}

#[test]
fn the_notice_for_a_page_is_openui_whatever_its_title() {
    for title in ["Sales", "He said \"hi\" \\ [x]", "línea\nnueva $a"] {
        assert_eq!(check_openui(&page_notice(title)), Ok(()), "{title:?}");
    }
}

#[tokio::test]
async fn dashboards_in_the_database_move_to_folders_once() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("test store");
    let owner = user(&store, "u-dash-move").await;
    let saved = store.save_dashboard(&owner, board(BOARD)).await.unwrap();
    assert_eq!(saved.folder, None);
    sqlx::query("UPDATE dashboards SET updated_at = now() - interval '9 days'")
        .execute(&store.pool)
        .await
        .unwrap();
    let before = store
        .get_dashboard(&owner, &saved.id)
        .await
        .unwrap()
        .unwrap();

    let dir = tempfile::tempdir().unwrap();
    assert_eq!(store.keep_dashboards_in(dir.path()).await.unwrap(), 1);
    let file = dir.path().join(&saved.id).join("dashboard.oui");
    assert_eq!(fs::read_to_string(&file).await.unwrap(), BOARD);

    // Moving is no change of the user's: the dashboard keeps its date.
    let moved = store
        .get_dashboard(&owner, &saved.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(moved.source, BOARD);
    assert_eq!(moved.updated_at, before.updated_at);

    // The next start leaves an edited file alone.
    fs::write(&file, EDITED).await.unwrap();
    let restarted = db.store().await.expect("test store");
    assert_eq!(restarted.keep_dashboards_in(dir.path()).await.unwrap(), 0);
    let edited = restarted
        .get_dashboard(&owner, &saved.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(edited.source, EDITED);
    assert!(edited.updated_at > before.updated_at);
}

#[tokio::test]
async fn a_broken_file_shows_the_last_good_source() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("test store");
    let owner = user(&store, "u-dash-broken").await;
    let dir = tempfile::tempdir().unwrap();
    store.keep_dashboards_in(dir.path()).await.unwrap();
    let saved = store.save_dashboard(&owner, board(BOARD)).await.unwrap();
    let file = saved.folder.unwrap().join("dashboard.oui");

    fs::write(&file, "root = Stack([missing])").await.unwrap();
    let shown = store.list_dashboards(&owner).await.unwrap().remove(0);
    assert_eq!(shown.source, BOARD);
    assert!(shown.problem.unwrap().contains("missing"));

    // Saving what is in the folder refuses it too, until it is fixed.
    let from_folder = || SaveDashboard {
        id: Some(&saved.id),
        source: None,
        ..board("")
    };
    assert!(store.save_dashboard(&owner, from_folder()).await.is_err());
    fs::write(&file, EDITED).await.unwrap();
    let fixed = store.save_dashboard(&owner, from_folder()).await.unwrap();
    assert_eq!((fixed.source.as_str(), fixed.problem), (EDITED, None));

    fs::remove_file(&file).await.unwrap();
    let kept = store.list_dashboards(&owner).await.unwrap().remove(0);
    assert_eq!(kept.source, EDITED);
}

#[tokio::test]
async fn a_file_older_than_the_last_save_is_not_shown() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("test store");
    let owner = user(&store, "u-dash-stale").await;
    let dir = tempfile::tempdir().unwrap();
    store.keep_dashboards_in(dir.path()).await.unwrap();
    let saved = store.save_dashboard(&owner, board(BOARD)).await.unwrap();

    // A run without the folder saves to the database only.
    let without = db.store().await.expect("test store");
    let update = SaveDashboard {
        id: Some(&saved.id),
        ..board(EDITED)
    };
    without.save_dashboard(&owner, update).await.unwrap();

    let shown = store.list_dashboards(&owner).await.unwrap().remove(0);
    assert_eq!(shown.source, EDITED);
}

#[tokio::test]
async fn a_page_lives_in_its_folder_and_goes_with_it() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("test store");
    let owner = user(&store, "u-dash-page").await;
    let other = user(&store, "u-dash-other").await;
    assert!(
        store
            .save_dashboard(&owner, page("<p>hi"))
            .await
            .unwrap_err()
            .to_string()
            .contains("no folder")
    );
    assert!(store.list_dashboards(&owner).await.unwrap().is_empty());

    let dir = tempfile::tempdir().unwrap();
    store.keep_dashboards_in(dir.path()).await.unwrap();
    let queries = vec![DashboardQuery {
        name: "quote".to_owned(),
        tool: "stock_quote".to_owned(),
        arguments: json!({ "symbol": "AAPL" }).as_object().unwrap().clone(),
    }];
    let saved = store
        .save_dashboard(
            &owner,
            SaveDashboard {
                description: Some("Prices"),
                queries: Some(queries.clone()),
                ..page("<p>hi")
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.queries, queries);
    // An app that only draws OpenUI gets something it can draw.
    assert_eq!(check_openui(&saved.source), Ok(()));

    let read = |user: UserKey, path: &'static str| {
        let (store, id) = (store.clone(), saved.id.clone());
        async move { store.dashboard_file(&user, &id, path, 0).await.unwrap() }
    };
    assert_eq!(
        read(owner.clone(), "index.html").await.unwrap().data,
        b"<p>hi"
    );
    assert!(read(other.clone(), "index.html").await.is_none());

    // An update that names only the title keeps the rest.
    let renamed = store
        .save_dashboard(
            &owner,
            SaveDashboard {
                id: Some(&saved.id),
                title: "Renamed",
                ..SaveDashboard::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(renamed.format, DashboardFormat::Html);
    assert_eq!(renamed.description, "Prices");
    assert_eq!(renamed.queries, queries);

    // Someone else can neither change it nor delete it.
    let theirs = SaveDashboard {
        id: Some(&saved.id),
        ..page("<p>theirs")
    };
    assert!(store.save_dashboard(&other, theirs).await.is_err());
    assert!(!store.delete_dashboard(&other, &saved.id).await.unwrap());
    assert_eq!(
        read(owner.clone(), "index.html").await.unwrap().data,
        b"<p>hi"
    );

    assert!(store.delete_dashboard(&owner, &saved.id).await.unwrap());
    assert!(!dir.path().join(&saved.id).exists());
}

#[tokio::test]
async fn the_files_of_an_openui_dashboard_are_not_served() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("test store");
    let owner = user(&store, "u-dash-openui").await;
    let dir = tempfile::tempdir().unwrap();
    store.keep_dashboards_in(dir.path()).await.unwrap();
    let saved = store.save_dashboard(&owner, board(BOARD)).await.unwrap();

    let file = store
        .dashboard_file(&owner, &saved.id, "dashboard.oui", 0)
        .await
        .unwrap();
    assert!(file.is_none());
}
