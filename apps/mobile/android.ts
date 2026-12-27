import {
  cpSync,
  existsSync,
  globSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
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

// The detector makes these classes by name, so a release build must not strip their constructors.
const rules = "src-tauri/gen/android/app/proguard-rules.pro";
if (existsSync(rules)) {
  const source = readFileSync(rules, "utf8");
  const keep =
    "-keep class * implements com.google.firebase.components.ComponentRegistrar { <init>(); }";
  if (!source.includes(keep)) writeFileSync(rules, `${source}\n${keep}\n`);
}

// HTML dashboards open in a WebView of their own, and sent files in other apps. Both are kept
// here: the project is generated.
const sources = "src-tauri/gen/android/app/src/main/java/app/thingy/mobile";
if (existsSync(sources)) {
  for (const plugin of ["DashboardPlugin.kt", "FilesPlugin.kt"]) {
    cpSync(`android/${plugin}`, `${sources}/${plugin}`);
  }
}

// The web view records dictation only when the app itself holds both of these.
// Android would also copy the saved chats into the user's cloud backup.
const manifest = "src-tauri/gen/android/app/src/main/AndroidManifest.xml";
if (existsSync(manifest)) {
  const source = readFileSync(manifest, "utf8");
  const missing = ["RECORD_AUDIO", "MODIFY_AUDIO_SETTINGS"]
    .map(
      (name) => `<uses-permission android:name="android.permission.${name}" />`,
    )
    .filter((line) => !source.includes(line));
  let updated = missing.length
    ? source.replace(
        "<application",
        missing.join("\n    ") + "\n    <application",
      )
    : source;
  updated = updated.includes("android:allowBackup=")
    ? updated.replace(
        /android:allowBackup="[^"]*"/,
        'android:allowBackup="false"',
      )
    : updated.replace(
        "<application",
        '<application android:allowBackup="false"',
      );
  if (updated !== source) writeFileSync(manifest, updated);
}

// Tauri's generated projects keep their own copies of the launcher artwork.
const icons = "src-tauri/target/launcher";
const resources = "src-tauri/gen/android/app/src/main/res";
const catalogs = globSync(
  "src-tauri/gen/apple/**/*.xcassets/AppIcon.appiconset",
);
if (existsSync(resources) || process.platform === "darwin" || catalogs.length) {
  await run([
    "icon",
    "src-tauri/icons/icon.png",
    "--ios-color",
    "#1c2523",
    "--output",
    icons,
  ]);
  if (existsSync(resources)) {
    cpSync(`${icons}/android`, resources, { recursive: true });
  }
  for (const catalog of catalogs) {
    cpSync(`${icons}/ios`, catalog, { recursive: true });
  }
}
