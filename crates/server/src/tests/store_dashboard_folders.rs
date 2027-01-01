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
async fn nothing_outside_a_dashboard_folder_is_served() {
    {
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

    {
        let (dir, folders) = folders().await;
        let other = dir.path().join("other");
        fs::create_dir(&other).await.unwrap();
        fs::write(other.join("index.html"), "other").await.unwrap();
        fs::symlink(&other, folders.folder(ID).unwrap())
            .await
            .unwrap();

        assert_eq!(text(&folders, "index.html").await, None);
    }
}
