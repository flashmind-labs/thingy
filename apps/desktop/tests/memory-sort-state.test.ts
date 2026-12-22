import test from "node:test";
import assert from "node:assert/strict";
import { memoryTime, sortMemories, type SortedMemory } from "../src/lists/memory-sort-state.ts";

type Mem = SortedMemory & { id: string };

const mem = (id: string, extra: Partial<Mem> = {}): Mem => ({ id, category: "General", updated: "2026-12-01", at: null, ...extra });
const ids = (list: Mem[]) => list.map(m => m.id);

test("newest first and oldest first go by when it happened", () => {
  const list = [
    mem("mid", { at: "2026-12-10T09:00:00Z" }),
    mem("new", { at: "2026-12-12T15:00:00Z" }),
    mem("old", { at: "2026-11-02T08:00:00Z" }),
  ];

  assert.deepEqual(ids(sortMemories(list, "newest")), ["new", "mid", "old"]);
  assert.deepEqual(ids(sortMemories(list, "oldest")), ["old", "mid", "new"]);
});

test("a memory with no time falls back to the day it was updated", () => {
  const list = [
    mem("timed", { at: "2026-12-10T09:00:00Z" }),
    mem("updated", { updated: "2026-12-11" }),
    mem("bad", { at: "not a date", updated: "2026-12-05" }),
  ];

  assert.deepEqual(ids(sortMemories(list, "newest")), ["updated", "timed", "bad"]);
  assert.equal(memoryTime(mem("x", { updated: "2026-12-11" }))?.getDate(), 11);
});
