import { cpSync, existsSync, globSync, readFileSync, writeFileSync } from "node:fs";
import { run } from "@tauri-apps/cli";

// Keep the detector in the APK so the first scan works without Play Services.
const path = "src-tauri/gen/android/app/build.gradle.kts";
if (existsSync(path)) {
  const script = readFileSync(path, "utf8");
  const detector = 'implementation("com.google.mlkit:barcode-scanning:17.3.0")';
  if (!script.includes(detector)) {
    writeFileSync(path, script + "\ndependencies { " + detector + " }\n");
  }
}

// Tauri's generated projects keep their own copies of the launcher artwork.
const icons = "src-tauri/target/launcher";
const resources = "src-tauri/gen/android/app/src/main/res";
const catalogs = globSync("src-tauri/gen/apple/**/*.xcassets/AppIcon.appiconset");
if (existsSync(resources) || process.platform === "darwin" || catalogs.length) {
  await run([
    "icon", "src-tauri/icons/icon.png",
    "--ios-color", "#1c2523",
    "--output", icons,
  ]);
  if (existsSync(resources)) {
    cpSync(`${icons}/android`, resources, { recursive: true });
  }
  for (const catalog of catalogs) {
    cpSync(`${icons}/ios`, catalog, { recursive: true });
  }
}
