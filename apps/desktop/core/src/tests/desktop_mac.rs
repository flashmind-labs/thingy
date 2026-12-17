use super::*;
use objc2_app_kit::NSDeviceRGBColorSpace;
use objc2_foundation::NSData;

/// A white picture `width` by `height` pixels, in 8-bit RGBA.
fn white(width: usize, height: usize) -> CFRetained<CGImage> {
    // SAFETY: null planes ask AppKit to allocate the pixels, and the sizes
    // describe 8-bit meshed RGBA, which it supports.
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            ptr::null_mut(),
            width as isize,
            height as isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            (width * 4) as isize,
            32,
        )
    }
    .expect("a bitmap");
    // SAFETY: the bitmap AppKit allocated is `width * 4 * height` bytes.
    unsafe { std::slice::from_raw_parts_mut(rep.bitmapData(), width * 4 * height) }.fill(0xFF);
    let image = rep.CGImage().expect("a picture of the bitmap");
    CFRetained::from(&*image)
}

/// The brightness of the pixel at `x`, `y` of a JPEG, from 0 to 255.
fn brightness(jpeg: &[u8], x: usize, y: usize) -> u8 {
    let rep = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(jpeg)).expect("a JPEG");
    let row = usize::try_from(rep.bytesPerRow()).unwrap();
    let pixel = usize::try_from(rep.bitsPerPixel()).unwrap() / 8;
    // SAFETY: the decoded bitmap holds `bytesPerRow * pixelsHigh` bytes.
    let data =
        unsafe { std::slice::from_raw_parts(rep.bitmapData(), row * rep.pixelsHigh() as usize) };
    data[y * row + x * pixel]
}

#[test]
fn masks_are_painted_into_the_jpeg() {
    let image = white(200, 100);
    let mask = Mask {
        x: 50.0,
        y: 20.0,
        width: 60.0,
        height: 40.0,
    };
    let jpeg = jpeg(&image, &[mask]).expect("a JPEG");
    assert!(brightness(&jpeg, 80, 40) < 40, "inside the mask is black");
    assert!(brightness(&jpeg, 10, 10) > 215, "outside it stays white");
    assert!(brightness(&jpeg, 150, 80) > 215, "outside it stays white");
}

#[test]
fn vision_reads_a_blank_picture_as_no_lines() {
    let image = white(320, 200);
    assert_eq!(read_text(&image).expect("Vision runs"), Vec::new());
}

/// Works in TextEdit behind the app in front, on a real Mac with
/// Accessibility and Screen Recording allowed:
/// `cargo test -p thingy-desktop-core background_works -- --ignored --nocapture`.
#[test]
#[ignore = "drives TextEdit on a real Mac"]
fn background_works_in_an_app_behind_the_front_window() {
    if !permissions().accessibility {
        eprintln!("skipped: Accessibility is not allowed for this process");
        return;
    }

    let file = std::env::temp_dir().join("thingy-background-check.txt");
    std::fs::write(&file, "").expect("a file to type into");
    let front = frontmost_pid();
    let pointer_was = pointer();
    background::set(background::Setting {
        on: true,
        bring_forward: false,
    });
    assert!(background::begin(None).background());

    let opened = Command::new("open")
        .args(["-g", "-a", "TextEdit"])
        .arg(&file)
        .status();
    eprintln!("open: {opened:?}");
    let Some((pid, _)) = behind::opened_app("TextEdit") else {
        panic!("TextEdit did not open");
    };
    background::target(pid, Some("TextEdit".into()));
    sleep(Duration::from_secs(2));

    let typed = type_text("hello from behind");
    eprintln!("type: {typed:?}");
    let field = focused_element().expect("TextEdit's text has the focus");
    let value = string_attr(&field, "AXValue").unwrap_or_default();
    eprintln!("TextEdit shows {value:?}");

    let key = key(&"cmd+a".parse().expect("a key"));
    eprintln!("key: {key:?}");

    let shot = behind::window_shot(pid, 800, false);
    eprintln!(
        "window shot: {:?}",
        shot.as_ref().map(|shot| shot.display).map_err(Clone::clone)
    );
    let frame = shot
        .as_ref()
        .ok()
        .map(|shot| shot.frame(1).map(|f| f.jpeg.len()));
    eprintln!("window picture: {frame:?}");

    let still_front = frontmost_pid();
    let pointer_now = pointer();
    background::end();
    let _ = Command::new("osascript")
        .args([
            "-e",
            "tell application \"TextEdit\" to close every document saving no",
        ])
        .output();
    let _ = std::fs::remove_file(&file);

    assert_eq!(still_front, front, "the app in front stayed in front");
    assert_eq!(pointer_now, pointer_was, "the pointer stayed");
    assert!(value.contains("hello from behind"), "{value:?}");
    assert!(matches!(typed, Reply::Done { .. }), "{typed:?}");
    assert!(shot.is_ok());
}
