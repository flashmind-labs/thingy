import test from "node:test";
import assert from "node:assert/strict";
import { gauge, tokens } from "../src/center/context-state.ts";

test("the gauge says what is left of the window and what is used", () => {
  assert.deepEqual(gauge({ used: 58_000, window: 200_000, compacts_at: 160_000 }), {
    kind: "shown", left: "142k left", title: "58k of 200k used, compacts at 160k",
    label: "Context: 142k tokens left. 58k of 200k used, compacts at 160k", fraction: 0.29, near: false,
  });
});

test("the gauge warns close to compaction and never goes below nothing left", () => {
  const near = gauge({ used: 150_000, window: 200_000, compacts_at: 160_000 });
  assert.equal(near.kind === "shown" && near.near, true);
  const over = gauge({ used: 210_000, window: 200_000, compacts_at: null });
  assert.equal(over.kind === "shown" && over.left, "0 left");
  assert.equal(over.kind === "shown" && over.fraction, 1);
  assert.equal(over.kind === "shown" && over.title, "210k of 200k used");
});

test("an unmeasured chat or window hides the gauge", () => {
  assert.deepEqual(gauge(null), { kind: "hidden" });
  assert.deepEqual(gauge({ used: null, window: 200_000, compacts_at: 160_000 }), { kind: "hidden" });
  assert.deepEqual(gauge({ used: 5000, window: null, compacts_at: null }), { kind: "hidden" });
  assert.deepEqual(gauge({ used: 5000, window: 0, compacts_at: null }), { kind: "hidden" });
});

test("token counts are short", () => {
  assert.equal(tokens(850), "850");
  assert.equal(tokens(58_400), "58k");
  assert.equal(tokens(1_048_576), "1M");
  assert.equal(tokens(1_250_000), "1.3M");
  assert.equal(tokens(12_000_000), "12M");
});
