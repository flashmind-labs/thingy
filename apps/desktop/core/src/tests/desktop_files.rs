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
