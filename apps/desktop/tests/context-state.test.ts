import test from "node:test";
import assert from "node:assert/strict";
import { gauge, tokens } from "../src/center/context-state.ts";

test("the gauge shows the tokens used and fills toward automatic compaction", () => {
  assert.deepEqual(gauge({ used: 178_000, window: 1_000_000, compacts_at: 250_000, auto_compact_off: false }), {
    kind: "shown", used: "178k",
    title: "178k used; compacts automatically at 250k (model window 1M)",
    label: "Context: 178k tokens used. 178k used; compacts automatically at 250k (model window 1M)",
    fraction: 0.712, near: false,
  });
});

test("the gauge warns close to compaction and never fills past full", () => {
  const near = gauge({ used: 150_000, window: 200_000, compacts_at: 160_000, auto_compact_off: false });
  assert.equal(near.kind === "shown" && near.near, true);
  const over = gauge({ used: 210_000, window: 200_000, compacts_at: null, auto_compact_off: false });
  assert.equal(over.kind === "shown" && over.used, "210k");
  assert.equal(over.kind === "shown" && over.fraction, 1);
  assert.equal(over.kind === "shown" && over.title, "210k of 200k used");
});

test("an unmeasured chat or window hides the gauge", () => {
  assert.deepEqual(gauge(null), { kind: "hidden" });
  assert.deepEqual(gauge({ used: null, window: 200_000, compacts_at: 160_000, auto_compact_off: false }), { kind: "hidden" });
  assert.deepEqual(gauge({ used: 5000, window: null, compacts_at: null, auto_compact_off: false }), { kind: "hidden" });
  assert.deepEqual(gauge({ used: 5000, window: 0, compacts_at: null, auto_compact_off: false }), { kind: "hidden" });
});

test("token counts are short", () => {
  assert.equal(tokens(850), "850");
  assert.equal(tokens(58_400), "58k");
  assert.equal(tokens(1_048_576), "1M");
  assert.equal(tokens(1_250_000), "1.3M");
  assert.equal(tokens(12_000_000), "12M");
});

test("with auto-compact off the gauge fills toward the whole window and says so", () => {
  const off = gauge({ used: 50_000, window: 200_000, compacts_at: null, auto_compact_off: true });
  assert.equal(off.kind === "shown" && off.used, "50k");
  assert.equal(off.kind === "shown" && off.title, "50k of 200k used; auto-compact off");
});
