import test from "node:test";
import assert from "node:assert/strict";
import { memorySection, memoryTime, parseMemorySort, sortMemories, type SortedMemory } from "../src/lists/memory-sort-state.ts";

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

test("ties and undated memories keep the server's order", () => {
  const list = [
    mem("a", { at: "2026-12-10T09:00:00Z" }),
    mem("none", { updated: "" }),
    mem("b", { at: "2026-12-10T09:00:00Z" }),
    mem("c", { at: "2026-12-10T09:00:00Z" }),
  ];

  assert.deepEqual(ids(sortMemories(list, "newest")), ["a", "b", "c", "none"]);
  assert.deepEqual(ids(sortMemories(list, "oldest")), ["a", "b", "c", "none"]);
});

test("by topic groups by category in the order each first appears", () => {
  const list = [mem("w1", { category: "Work" }), mem("h1", { category: "Home" }), mem("o1", { category: "" }), mem("w2", { category: "Work" })];

  assert.deepEqual(ids(sortMemories(list, "topic")), ["w1", "w2", "h1", "o1"]);
  assert.equal(memorySection(list[2], "topic"), "Other");
});

test("sorted by time, rows sit under their day", () => {
  const now = new Date(2026, 11, 18, 12);
  const at = (y: number, mo: number, d: number, h: number) => new Date(y, mo, d, h).toISOString();

  assert.equal(memorySection(mem("t", { at: at(2026, 11, 18, 1) }), "newest", now), "Today");
  assert.equal(memorySection(mem("y", { at: at(2026, 11, 17, 23) }), "newest", now), "Yesterday");
  assert.equal(memorySection(mem("d", { at: at(2026, 11, 12, 9) }), "oldest", now), "12 Dec");
  assert.equal(memorySection(mem("u", { updated: "2025-03-04" }), "newest", now), "4 Mar 2025");
  assert.equal(memorySection(mem("n", { updated: "" }), "newest", now), "Undated");
});

test("a filtered list sorts what the filter kept", () => {
  const all = [
    mem("you-old", { at: "2026-12-01T09:00:00Z" }),
    mem("project", { at: "2026-12-15T09:00:00Z" }),
    mem("you-new", { at: "2026-12-14T09:00:00Z" }),
  ];
  const you = new Set(["you-old", "you-new"]);

  assert.deepEqual(ids(sortMemories(all.filter(m => you.has(m.id)), "newest")), ["you-new", "you-old"]);
});

test("a stored choice this app does not know reads as by topic", () => {
  assert.equal(parseMemorySort("oldest"), "oldest");
  assert.equal(parseMemorySort("sideways"), "topic");
  assert.equal(parseMemorySort(null), "topic");
});
