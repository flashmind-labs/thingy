use std::{fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=android/MainActivity.kt");
    let src = Path::new("android/MainActivity.kt");
    let dst = Path::new("gen/android/app/src/main/java/app/thingy/mobile/MainActivity.kt");
    if src.exists() && dst.parent().is_some_and(Path::exists) {
        let _ = fs::copy(src, dst);
    }

    let manifest = Path::new("gen/android/app/src/main/AndroidManifest.xml");
    if let Ok(mut xml) = fs::read_to_string(manifest) {
        const INTERNET: &str = "<uses-permission android:name=\"android.permission.INTERNET\" />";
        const CAMERA: &str = "<uses-permission android:name=\"android.permission.CAMERA\" />";
        // Android hides the camera app from an app that does not say it looks for one.
        const CAMERA_APP: &str = "<queries><intent><action android:name=\"android.media.action.IMAGE_CAPTURE\" /></intent></queries>";

        for line in [CAMERA, CAMERA_APP] {
            if !xml.contains(line) {
                xml = xml.replacen(INTERNET, &format!("{INTERNET}\n    {line}"), 1);
                let _ = fs::write(manifest, &xml);
            }
        }
    }

    tauri_build::build()
}
