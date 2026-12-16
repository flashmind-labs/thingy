import test from "node:test";
import assert from "node:assert/strict";
import { UNSET, clampWidth, importChange, readAppearance } from "../src/ui/appearance-state.ts";

test("the saved appearance reads with what is unknown left unset", () => {
  assert.equal(readAppearance(null), null);
  assert.deepEqual(readAppearance({}), UNSET);
  assert.deepEqual(readAppearance({ skin: "paper", detail: "full", side_width: 900 }), { skin: "paper", detail: "full", side_width: 420 });
  assert.deepEqual(readAppearance({ skin: 3, detail: "most", side_width: "wide" }), UNSET);
});

test("a window hands over only what the app has not saved", () => {
  const kept = { skin: "quiet", detail: "full" as const, side_width: 300 };
  assert.deepEqual(importChange(UNSET, kept), kept);
  assert.deepEqual(importChange({ skin: "paper", detail: null, side_width: 200 }, kept), { skin: null, detail: "full", side_width: null });
  assert.equal(importChange(kept, { ...kept, skin: "paper" }), null);
  assert.equal(importChange(UNSET, UNSET), null);
});

test("the sidebar width stays in range", () => {
  assert.equal(clampWidth(null), 224);
  assert.equal(clampWidth("x"), 224);
  assert.equal(clampWidth("100"), 180);
  assert.equal(clampWidth(250.4), 250);
});
