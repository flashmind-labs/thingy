import test from "node:test";
import assert from "node:assert/strict";
import { compactionNote, compactsAt, parseCap, parsePercent } from "../src/settings/compaction-state.ts";

const DEFAULTS = { enabled: true, percent: 80, cap_tokens: 250_000 };

test("compacts at the share of the window or the cap, as the server does", () => {
  assert.equal(compactsAt(DEFAULTS, 1_000_000), 250_000);
  assert.equal(compactsAt(DEFAULTS, 200_000), 160_000);
  assert.equal(compactsAt({ ...DEFAULTS, percent: 50 }, 200_000), 100_000);
  // Never past the room kept for the reply.
  assert.equal(compactsAt({ ...DEFAULTS, percent: 95 }, 128_000), 111_616);
  assert.equal(compactsAt({ ...DEFAULTS, enabled: false }, 200_000), null);
});

test("the note says what the setting gives on the chat model", () => {
  assert.equal(compactionNote(DEFAULTS, "Model A", 200_000), "Chats on Model A (200K window) compact at 160K tokens: 80% of the model's window, at most 250K tokens.");
  assert.equal(compactionNote(DEFAULTS, "Model A", null), "Chats compact at 80% of the model's window, at most 250K tokens.");
  assert.equal(compactionNote({ ...DEFAULTS, enabled: false }, "Model A", 200_000), "Off: a chat is summarized only when it no longer fits the model's window.");
});

test("a typed cap takes K and M suffixes and stays inside the server's bounds", () => {
  assert.deepEqual(parseCap("180k"), { ok: true, value: 180_000 });
  assert.deepEqual(parseCap("1.5M"), { ok: true, value: 1_500_000 });
  assert.deepEqual(parseCap(" 250K "), { ok: true, value: 250_000 });
  assert.deepEqual(parseCap("120,000"), { ok: true, value: 120_000 });
  assert.deepEqual(parseCap("8000"), { ok: true, value: 8_000 });
  assert.deepEqual(parseCap("10M"), { ok: true, value: 10_000_000 });
  assert.deepEqual(parseCap("7k"), { ok: false, error: "7K tokens is out of range: pick 8K to 10M." });
  assert.deepEqual(parseCap("11m"), { ok: false, error: "11M tokens is out of range: pick 8K to 10M." });
  assert.deepEqual(parseCap("lots"), { ok: false, error: "Type a number of tokens, such as 180K or 1.5M, from 8K to 10M." });
  assert.equal(parseCap("").ok, false);
});

test("a typed percent is a whole number from 10 to 100", () => {
  assert.deepEqual(parsePercent("70"), { ok: true, value: 70 });
  assert.deepEqual(parsePercent("70%"), { ok: true, value: 70 });
  assert.deepEqual(parsePercent("100"), { ok: true, value: 100 });
  assert.deepEqual(parsePercent("5"), { ok: false, error: "5% is out of range: pick 10% to 100%." });
  assert.deepEqual(parsePercent("101"), { ok: false, error: "101% is out of range: pick 10% to 100%." });
  assert.deepEqual(parsePercent("62.5"), { ok: false, error: "Type a whole percent from 10 to 100." });
});
