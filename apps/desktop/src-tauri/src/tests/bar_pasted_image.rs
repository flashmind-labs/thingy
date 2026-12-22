use super::*;

#[test]
fn only_pictures_are_read() {
    assert_eq!(ImageType::of(Path::new("/x/A.JPG")), Some(ImageType::Jpeg));
    assert_eq!(ImageType::of(Path::new("/x/a.webp")), Some(ImageType::Webp));
    assert_eq!(ImageType::of(Path::new("/x/notes.txt")), None);
    assert!(read(Path::new("/x/notes.txt")).is_err());
}
