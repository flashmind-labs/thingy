use super::{file_name, save_download};

#[test]
fn file_name_stays_in_its_folder() {
    assert_eq!(file_name("Pass.pdf"), "Pass.pdf");
    assert_eq!(file_name("../../etc/passwd"), "passwd");
    assert_eq!(file_name(".hidden"), "hidden");
    assert_eq!(file_name(".."), "file");
    assert_eq!(file_name(""), "file");
}

#[test]
fn a_download_saves_under_a_free_name_inside_downloads() {
    let dir = std::env::temp_dir().join(format!("thingy-save-download-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();

    let first = save_download(&dir, "../menu", Some("application/pdf"), b"%PDF").unwrap();
    assert_eq!(first, dir.join("menu.pdf"));
    assert_eq!(std::fs::read(&first).unwrap(), b"%PDF");

    let second = save_download(&dir, "menu.pdf", None, b"again").unwrap();
    assert_eq!(second, dir.join("menu 2.pdf"));
    assert!(!dir.join("menu 2.pdf.part").exists());

    std::fs::remove_dir_all(&dir).unwrap();
}
