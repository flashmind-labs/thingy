use super::{build_zip_archive, crc32_ieee, deduplicate_zip_names, file_name, save_download};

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

#[test]
fn zip_archive_deduplicates_names_and_writes_valid_pkzip_headers() {
    assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);

    let deduped = deduplicate_zip_names(&[
        "wrist.jpg".into(),
        "../wrist.jpg".into(),
        "unique.png".into(),
    ]);
    assert_eq!(deduped, vec!["01-wrist.jpg", "02-wrist.jpg", "unique.png"]);

    let zip = build_zip_archive(&[
        ("01-wrist.jpg".into(), b"jpeg-one".to_vec()),
        ("02-wrist.jpg".into(), b"jpeg-two".to_vec()),
    ])
    .unwrap();
    assert_eq!(&zip[0..4], &0x0403_4B50_u32.to_le_bytes());
    let eocd_pos = zip.len() - 22;
    assert_eq!(&zip[eocd_pos..eocd_pos + 4], &0x0605_4B50_u32.to_le_bytes());
    let count = u16::from_le_bytes([zip[eocd_pos + 10], zip[eocd_pos + 11]]);
    assert_eq!(count, 2);
}
