use std::{fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=android/MainActivity.kt");
    let src = Path::new("android/MainActivity.kt");
    let dst = Path::new("gen/android/app/src/main/java/app/thingy/mobile/MainActivity.kt");
    if src.exists() && dst.parent().is_some_and(Path::exists) {
        let _ = fs::copy(src, dst);
    }
    tauri_build::build()
}
