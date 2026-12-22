use super::*;

const ID: &str = "0b7f6f0e-54a5-4d3c-9a39-0c2f7a6f1a11";

async fn folders() -> (tempfile::TempDir, DashboardFolders) {
    let dir = tempfile::tempdir().unwrap();
    let folders = DashboardFolders::open(&dir.path().join("dashboards"))
        .await
        .unwrap();
    (dir, folders)
}

async fn text(folders: &DashboardFolders, path: &str) -> Option<String> {
    let part = folders.part(ID, path, 0, 1024).await.unwrap()?;
    Some(String::from_utf8(part.data).unwrap())
}

#[tokio::test]
async fn a_file_is_served_in_parts_from_its_folder() {
    let (_dir, folders) = folders().await;
    folders
        .write(ID, "index.html", "hello", Utc::now())
        .await
        .unwrap();
    let folder = folders.folder(ID).unwrap();
    fs::create_dir(folder.join("img")).await.unwrap();
    fs::write(folder.join("img/a.svg"), "<svg/>").await.unwrap();

    let part = folders.part(ID, "index.html", 2, 2).await.unwrap().unwrap();
    assert_eq!((part.data.as_slice(), part.size), (b"ll".as_slice(), 5));
    assert_eq!(text(&folders, "img/a.svg").await.unwrap(), "<svg/>");

    let past = folders.part(ID, "index.html", 9, 2).await.unwrap().unwrap();
    assert!(past.data.is_empty());
}

#[tokio::test]
async fn nothing_outside_the_folder_is_served() {
    let (dir, folders) = folders().await;
    folders
        .write(ID, "index.html", "hello", Utc::now())
        .await
        .unwrap();
    let folder = folders.folder(ID).unwrap();
    let secret = dir.path().join("key");
    fs::write(&secret, "secret").await.unwrap();
    fs::symlink(&secret, folder.join("link.txt")).await.unwrap();
    fs::symlink(dir.path(), folder.join("up")).await.unwrap();
    fs::symlink(folder.join("index.html"), folder.join("same.html"))
        .await
        .unwrap();

    for path in [
        "../../key",
        "img/../../../key",
        "link.txt",
        "up/key",
        "/etc/hostname",
        "",
        ".",
        "up",
        "missing.js",
        "index.html/x",
        "a\0b",
    ] {
        assert_eq!(text(&folders, path).await, None, "{path:?}");
    }

    assert_eq!(text(&folders, "same.html").await.unwrap(), "hello");
}

#[tokio::test]
async fn a_folder_that_is_a_link_elsewhere_serves_nothing() {
    let (dir, folders) = folders().await;
    let other = dir.path().join("other");
    fs::create_dir(&other).await.unwrap();
    fs::write(other.join("index.html"), "other").await.unwrap();
    fs::symlink(&other, folders.folder(ID).unwrap())
        .await
        .unwrap();

    assert_eq!(text(&folders, "index.html").await, None);
}

#[tokio::test]
async fn an_id_that_is_no_uuid_has_no_folder() {
    let (_dir, folders) = folders().await;

    for id in ["..", "../..", "", "dash-1", "/etc"] {
        assert_eq!(folders.folder(id), None, "{id:?}");
        assert!(folders.part(id, "hostname", 0, 9).await.unwrap().is_none());
        folders.remove(id).await.unwrap();
    }
}

#[tokio::test]
async fn a_change_to_any_file_dates_the_folder() {
    let (_dir, folders) = folders().await;
    let old = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
    folders.write(ID, "index.html", "hello", old).await.unwrap();
    assert_eq!(folders.changed(ID).await, Some(old));

    let new = DateTime::from_timestamp(1_700_000_500, 0).unwrap();
    folders.write(ID, "data.json", "{}", new).await.unwrap();
    assert_eq!(folders.changed(ID).await, Some(new));
}
