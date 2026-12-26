use std::{fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=android/MainActivity.kt");
    let src = Path::new("android/MainActivity.kt");
    let dst = Path::new("gen/android/app/src/main/java/app/thingy/mobile/MainActivity.kt");
    if src.exists() && dst.parent().is_some_and(Path::exists) {
        let _ = fs::copy(src, dst);
    }

    let manifest = Path::new("gen/android/app/src/main/AndroidManifest.xml");
    if let Ok(xml) = fs::read_to_string(manifest) {
        const CAMERA: &str = "android.permission.CAMERA";
        if !xml.contains(CAMERA) {
            if let Some(updated) = xml.replacen(
                "<uses-permission android:name=\"android.permission.INTERNET\" />",
                "<uses-permission android:name=\"android.permission.INTERNET\" />\n    <uses-permission android:name=\"android.permission.CAMERA\" />",
                1,
            ).into() {
                let _ = fs::write(manifest, updated);
            }
        }
    }

    tauri_build::build()
}
