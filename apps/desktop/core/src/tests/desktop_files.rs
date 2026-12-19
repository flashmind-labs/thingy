use super::*;
use std::io::Write;

#[test]
fn reads_a_file_and_names_it() {
    let mut file = tempfile::Builder::new().suffix(".pdf").tempfile().unwrap();
    file.write_all(b"%PDF-1.7").unwrap();

    let Reply::File(read) = read(file.path()) else {
        panic!("the file");
    };
    assert_eq!(read.data, b"%PDF-1.7");
    assert!(read.name.ends_with(".pdf"), "{}", read.name);
}

#[test]
fn a_missing_file_a_folder_or_a_relative_path_fails() {
    let dir = tempfile::tempdir().unwrap();

    for path in [
        dir.path().join("missing.png"),
        dir.path().to_owned(),
        "notes.txt".into(),
    ] {
        assert!(
            matches!(read(&path), Reply::Failed { .. }),
            "{}",
            path.display()
        );
    }
}

#[test]
fn a_tilde_is_the_home_folder() {
    let home = Path::new("/Users/someone");
    assert_eq!(
        expand(Path::new("~/Desktop/a.png"), Some(home)),
        home.join("Desktop/a.png")
    );
    assert_eq!(
        expand(Path::new("/tmp/a.png"), Some(home)),
        Path::new("/tmp/a.png")
    );
}

#[test]
fn saves_a_file_making_its_folders() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Finance/HSBC/statement.pdf");

    let Reply::Saved(saved) = save(&path, b"%PDF-1.7", false) else {
        panic!("saved");
    };
    assert_eq!(saved.path, path);
    assert_eq!(saved.size, 8);
    assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-1.7");
}

#[test]
fn an_existing_file_is_kept_unless_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, b"old").unwrap();

    let Reply::Failed { reason, .. } = save(&path, b"new", false) else {
        panic!("refused");
    };
    assert!(reason.contains("already exists"), "{reason}");
    assert_eq!(std::fs::read(&path).unwrap(), b"old");

    assert!(matches!(save(&path, b"new", true), Reply::Saved(_)));
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
}

#[test]
fn a_folder_or_a_relative_path_is_not_saved_to() {
    let dir = tempfile::tempdir().unwrap();

    for path in [dir.path().to_owned(), "notes.txt".into()] {
        assert!(
            matches!(save(&path, b"x", true), Reply::Failed { .. }),
            "{}",
            path.display()
        );
    }
}

#[test]
fn a_save_to_the_home_folder_expands_the_tilde() {
    let home = tempfile::tempdir().unwrap();
    let path = expand(Path::new("~/Documents/a.txt"), Some(home.path()));

    assert!(matches!(save_at(&path, b"x", false), Ok(_)));
    assert_eq!(
        std::fs::read(home.path().join("Documents/a.txt")).unwrap(),
        b"x"
    );
}
