import { test } from "node:test";
import assert from "node:assert/strict";
import { MAX_BYTES, canSave, sizeLabel } from "../src/settings/instructions-state.ts";

test("Save waits for a change the server would take", () => {
  assert.equal(canSave("", ""), false);
  assert.equal(canSave("Be brief.\n", "Be brief."), false);
  assert.equal(canSave("Be brief.", ""), true);
  assert.equal(canSave("", "Be brief."), true);
  assert.equal(canSave("é".repeat(MAX_BYTES / 2 + 1), ""), false);
});

test("the size reads in KB of UTF-8", () => {
  assert.equal(sizeLabel("a".repeat(410)), "Markdown · 0.4 of 16 KB");
});
