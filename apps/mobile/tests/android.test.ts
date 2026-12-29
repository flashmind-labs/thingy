import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  cpSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

for (const application of [
  "<application>",
  '<application android:allowBackup="true">',
]) {
  test("turns Android backup off in " + application, (t) => {
    const project = mkdtempSync(join(tmpdir(), "android-"));
    t.after(() => rmSync(project, { recursive: true, force: true }));
    const main = join(project, "src-tauri/gen/android/app/src/main");
    mkdirSync(main, { recursive: true });
    const manifest = join(main, "AndroidManifest.xml");
    // On macOS the script also draws the launcher icons.
    mkdirSync(join(project, "src-tauri/icons"), { recursive: true });
    cpSync(
      "src-tauri/icons/icon.png",
      join(project, "src-tauri/icons/icon.png"),
    );
    writeFileSync(
      manifest,
      "<manifest>\n    " + application + "</application>\n</manifest>\n",
    );
    const run = () => {
      execFileSync(process.execPath, [resolve("android.ts")], { cwd: project });
      return readFileSync(manifest, "utf8");
    };

    const first = run();
    assert.equal(
      first.match(/android:allowBackup="[^"]*"/g)?.join(),
      'android:allowBackup="false"',
    );
    assert.equal(run(), first);
  });
}

// Android hands the app each address that one of these matches, so they stay narrow.
test("Android opens share links and no other address", () => {
  const config = JSON.parse(
    readFileSync("src-tauri/tauri.android.conf.json", "utf8"),
  );
  assert.deepEqual(config.plugins["deep-link"].mobile, [
    { scheme: ["thingy"], host: "share" },
    { scheme: ["https"], host: "thingy.flashmind.com", path: ["/s"] },
  ]);
});
