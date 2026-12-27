import test from "node:test";
import assert from "node:assert/strict";
import { type Themes, UNSET, importChange, mergeAppearance, pickSkin, readAppearance, readThemes, shownSkin, themesChange } from "../src/ui/appearance-state.ts";

test("the saved appearance reads with what is unknown left unset", () => {
  assert.equal(readAppearance(null), null);
  assert.deepEqual(readAppearance({}), UNSET);
  assert.deepEqual(readAppearance({ skin: "paper", light_skin: 1, dark_skin: "nord", detail: "full", side_width: 900 }), { skin: "paper", light_skin: null, dark_skin: "nord", detail: "full", side_width: 420 });
  assert.deepEqual(readAppearance({ skin: 3, detail: "most", side_width: "wide" }), UNSET);
});

test("a window hands over only what the app has not saved", () => {
  const kept = { ...UNSET, skin: "quiet", detail: "full" as const, side_width: 300 };
  assert.deepEqual(importChange(UNSET, kept), kept);
  assert.deepEqual(importChange({ ...UNSET, skin: "paper", side_width: 200 }, kept), { ...UNSET, detail: "full", side_width: null });
  assert.equal(importChange(kept, { ...kept, skin: "paper" }), null);
  assert.deepEqual(importChange(kept, { ...kept, dark_skin: "nord" }), { ...UNSET, dark_skin: "nord" });
  assert.equal(importChange(UNSET, UNSET), null);
});

test("nothing picked, or a skin this app does not know, follows the system in Classic", () => {
  const classic: Themes = { mode: "system", light: "classic-light", dark: "classic" };
  assert.deepEqual(readThemes(UNSET), classic);
  assert.deepEqual(readThemes({ ...UNSET, skin: "gone", light_skin: "nord", dark_skin: "paper" }), classic);
  assert.equal(shownSkin(classic, true), "classic-light");
  assert.equal(shownSkin(classic, false), "classic");
});

test("a skin fixed before there were sides stays, and System then keeps it for its side", () => {
  const saved = { ...UNSET, skin: "tokyo" };
  const themes = readThemes(saved);
  assert.equal(shownSkin(themes, true), "tokyo");

  const system = readThemes(mergeAppearance(saved, themesChange({ ...themes, mode: "system" })));
  assert.deepEqual(system, { mode: "system", light: "classic-light", dark: "tokyo" });
});

test("a pick changes its side, and moves the windows only while they keep to one theme", () => {
  const system = pickSkin(readThemes(UNSET), "nord");
  assert.deepEqual(system, { mode: "system", light: "classic-light", dark: "nord" });
  assert.equal(shownSkin(system, true), "classic-light");
  assert.deepEqual(pickSkin({ ...system, mode: "dark" }, "warm"), { mode: "light", light: "warm", dark: "nord" });
});

test("what is saved reads back as the same themes", () => {
  for (const mode of ["system", "light", "dark"] as const) {
    const themes: Themes = { mode, light: "warm", dark: "nord" };
    assert.deepEqual(readThemes(themesChange(themes)), themes);
  }
});
