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
