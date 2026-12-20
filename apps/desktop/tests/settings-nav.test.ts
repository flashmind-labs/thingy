import test from "node:test";
import assert from "node:assert/strict";
import { FIRST_PAGE, fitPath, openSub, parsePath, parseSub, pathKey, recallPath, rememberPath, selectPage, type SettingsPage } from "../src/settings/settings-nav.ts";

const ALL: SettingsPage[] = ["general", "computer", "privacy", "voice", "appearance", "models", "apps", "secrets", "devices"];

test("a kept page that makes no sense opens General, or its page", () => {
  assert.equal(parsePath("nonsense"), null);
  assert.equal(parsePath(""), null);
  assert.equal(parsePath("weird"), null);
  assert.deepEqual(recallPath({ getItem: () => "weird", setItem: () => {} }), FIRST_PAGE);
  assert.deepEqual(parsePath("apps/weird"), { page: "apps", sub: null });
  // A subpage kept under the wrong page is dropped.
  assert.deepEqual(parsePath("devices/app:gmail"), { page: "devices", sub: null });
  assert.equal(parseSub("constructor:x"), null);
  // An id may hold colons of its own.
  assert.deepEqual(parsePath(pathKey(openSub({ kind: "mcp", id: "a:b" }))), openSub({ kind: "mcp", id: "a:b" }));
  const broken = { getItem: () => { throw new Error("blocked"); }, setItem: () => { throw new Error("blocked"); } };
  assert.deepEqual(recallPath(broken), FIRST_PAGE);
  assert.doesNotThrow(() => rememberPath(broken, selectPage("apps")));
  assert.deepEqual(recallPath(null), FIRST_PAGE);
});

test("a restored page falls back when it is not shown or its subpage is gone", () => {
  const shown = ALL.filter(p => p !== "appearance");
  assert.deepEqual(fitPath(selectPage("appearance"), shown), { page: "general", sub: null });
  const app = openSub({ kind: "app", id: "notion" });
  assert.deepEqual(fitPath(app, shown, () => false), { page: "apps", sub: null });
  assert.deepEqual(fitPath(app, shown, () => true), app);
  // Unlinked, Settings shows General and Account only.
  assert.deepEqual(fitPath(openSub({ kind: "app", id: "notion" }), ["general", "devices"]), { page: "general", sub: null });
});

test("pages split out of General are kept and restored, and fall back to General where they are not shown", () => {
  assert.deepEqual(parsePath("general"), FIRST_PAGE);
  for (const page of ["computer", "privacy", "voice"] as const) assert.deepEqual(parsePath(pathKey(selectPage(page))), selectPage(page));
  // Not a Mac: no Computer or Privacy page.
  const notMac = ALL.filter(p => p !== "computer" && p !== "privacy");
  assert.deepEqual(fitPath(selectPage("privacy"), notMac), FIRST_PAGE);
  assert.deepEqual(fitPath(selectPage("voice"), notMac), selectPage("voice"));
});
