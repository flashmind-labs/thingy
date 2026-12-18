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
