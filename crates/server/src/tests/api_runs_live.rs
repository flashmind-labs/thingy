use super::*;

fn frame(jpeg: Vec<u8>) -> LiveFrame {
    LiveFrame { jpeg, age_ms: 0 }
}

fn jpeg(len: usize) -> LiveFrame {
    let mut data = vec![0xff, 0xd8, 0xff];
    data.resize(len.max(3), 0);
    frame(data)
}

#[test]
fn chat_live_checks_its_frames() {
    let small = || jpeg(10);
    // The largest picture whose base64 still fits.
    let most = MAX_IMAGE_BYTES / 4 * 3;

    assert!(check_frames(&[small()]).is_ok());
    assert!(check_frames(&[small(), small(), small(), small()]).is_ok());
    assert!(check_frames(&[jpeg(most)]).is_ok());

    let refused = [
        Vec::new(),
        (0..=MAX_LIVE_FRAMES).map(|_| small()).collect(),
        vec![jpeg(most + 1)],
        vec![small(), frame(b"\x89PNG\r\n".to_vec())],
        vec![frame(Vec::new())],
    ];

    for frames in refused {
        assert!(matches!(
            check_frames(&frames),
            Err(ApiError::BadRequest { .. })
        ));
    }
}
