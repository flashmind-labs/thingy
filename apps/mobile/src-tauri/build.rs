use std::{fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=android");
    let sources = Path::new("gen/android/app/src/main/java/app/thingy/mobile");
    if sources.exists() {
        for file in ["MainActivity.kt", "PhotosPlugin.kt", "SpeechPlugin.kt"] {
            let _ = fs::copy(Path::new("android").join(file), sources.join(file));
        }
    }

    let manifest = Path::new("gen/android/app/src/main/AndroidManifest.xml");
    if let Ok(mut xml) = fs::read_to_string(manifest) {
        const INTERNET: &str = "<uses-permission android:name=\"android.permission.INTERNET\" />";
        const CAMERA: &str = "<uses-permission android:name=\"android.permission.CAMERA\" />";
        // Android hides the camera app from an app that does not say it looks for one.
        const CAMERA_APP: &str = "<queries><intent><action android:name=\"android.media.action.IMAGE_CAPTURE\" /></intent></queries>";

        // As with the system's speech recognition.
        const RECOGNITION: &str = "<queries><intent><action android:name=\"android.speech.RecognitionService\" /></intent></queries>";

        const PICTURES: &str = "<uses-permission android:name=\"android.permission.READ_MEDIA_IMAGES\" />";
        const SHARED_PICTURES: &str = "<uses-permission android:name=\"android.permission.READ_MEDIA_VISUAL_USER_SELECTED\" />";
        // Android 12 and older have only this one for pictures.
        const STORAGE: &str = "<uses-permission android:name=\"android.permission.READ_EXTERNAL_STORAGE\" android:maxSdkVersion=\"32\" />";

        for line in [CAMERA, CAMERA_APP, RECOGNITION, PICTURES, SHARED_PICTURES, STORAGE] {
            if !xml.contains(line) {
                xml = xml.replacen(INTERNET, &format!("{INTERNET}\n    {line}"), 1);
                let _ = fs::write(manifest, &xml);
            }
        }
    }

    tauri_build::build()
}
