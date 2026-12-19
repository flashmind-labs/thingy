import test from "node:test";
import assert from "node:assert/strict";
import { compactionNote, compactsAt } from "../src/settings/compaction-state.ts";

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
