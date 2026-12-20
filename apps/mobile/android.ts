import { existsSync, readFileSync, writeFileSync } from "node:fs";

// Keep the detector in the APK so the first scan works without Play Services.
const path = "src-tauri/gen/android/app/build.gradle.kts";
if (existsSync(path)) {
  const script = readFileSync(path, "utf8");
  const detector = 'implementation("com.google.mlkit:barcode-scanning:17.3.0")';
  if (!script.includes(detector)) {
    writeFileSync(path, script + "\ndependencies { " + detector + " }\n");
  }
}
