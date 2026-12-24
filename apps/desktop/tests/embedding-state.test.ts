import test from "node:test";
import assert from "node:assert/strict";
import { litModel, moveView, pickerLocked, pickFor, type EmbeddingSettings } from "../src/settings/embedding-state.ts";

const GEMINI = { id: "google/gemini-embedding-2", label: "Gemini Embedding 2", dimensions: 3072, usd_per_million: 0.2, direct: false };
const SMALL = { id: "openai/text-embedding-3-small", label: "OpenAI text-embedding-3-small", dimensions: 1536, usd_per_million: 0.02, direct: false };
const SETTLED: EmbeddingSettings = { models: [GEMINI, SMALL], default: GEMINI.id, picked: null, current: GEMINI.id, moving: null };

test("the default is sent as no pick, any other model by its id", () => {
  assert.equal(pickFor(SETTLED, GEMINI.id), null);
  assert.equal(pickFor(SETTLED, SMALL.id), SMALL.id);
});

test("a move greys the list out and says how far it got", () => {
  const moving = { ...SETTLED, picked: SMALL.id, moving: { to: SMALL.id, done: 1240, total: 3800, error: null } };
  assert.deepEqual(moveView(moving), { kind: "moving", line: "Moving 1,240 of 3,800 memories to OpenAI text-embedding-3-small" });
  assert.equal(litModel(moving), SMALL.id);
  assert.equal(pickerLocked(moving), true);

  const again = { ...SETTLED, moving: { to: GEMINI.id, done: 3, total: 5, error: null } };
  assert.deepEqual(moveView(again), { kind: "moving", line: "Embedding 3 of 5 memories again with Gemini Embedding 2" });
});

test("a stopped move unlocks the list, says why and where it goes back to", () => {
  const failed = { ...SETTLED, picked: SMALL.id, moving: { to: SMALL.id, done: 16, total: 40, error: "404: no endpoint" } };
  assert.deepEqual(moveView(failed), { kind: "failed", line: "Moving 16 of 40 memories to OpenAI text-embedding-3-small stopped.", error: "404: no endpoint", back: "Gemini Embedding 2" });
  assert.equal(pickerLocked(failed), false);
});
