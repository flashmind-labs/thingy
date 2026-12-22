import test from "node:test";
import assert from "node:assert/strict";
import { rank, type Entry, type HitKind, type PaletteIndex } from "../src/center/palette-rank.ts";

function entry(kind: HitKind, title: string, id = title, detail = ""): Entry {
  return { kind, id, title, detail, updated_at: null, archived: false, keys: [title.toLowerCase()] };
}

function index(lists: Partial<PaletteIndex> = {}): PaletteIndex {
  return { actions: [], settings: [], chats: [], memories: [], routines: [], ...lists };
}

const titles = (hits: Entry[]) => hits.map(h => h.title);

test("a prefix beats a word start, which beats a substring", () => {
  const routines = ["Prebrief", "Morning brief", "Brief review"].map(t => entry("routine", t));
  assert.deepEqual(titles(rank("bri", index({ routines }))), ["Brief review", "Morning brief", "Prebrief"]);
});

test("nothing typed lists every action, then the newest chats", () => {
  const actions = [entry("action", "Home"), entry("action", "Settings")];
  const chats = Array.from({ length: 7 }, (_, i) => entry("chat", `chat ${i}`));
  const hits = rank("", index({ actions, chats }));
  assert.deepEqual(titles(hits), ["Home", "Settings", "chat 0", "chat 1", "chat 2", "chat 3", "chat 4"]);
});

test("a title match beats a chat found only by its text", () => {
  const chats = [entry("chat", "Groceries", "a"), entry("chat", "Trip plan", "b")];
  const text = [entry("chat", "Groceries", "a", "...trip...")];
  const hits = rank("trip", index({ chats }), text);
  assert.deepEqual(hits.map(h => h.id), ["b", "a"]);
  assert.equal(hits[1].detail, "...trip...");
});

test("the top hit leads when several groups match, and lists once", () => {
  const hits = rank("acme", index({
    settings: [entry("setting", "Acme account")],
    routines: [entry("routine", "Acme digest")],
    chats: [entry("chat", "Acme ideas")],
  }));
  assert.equal(hits[0].kind, "setting");
  assert.equal(hits[0].top, true);
  assert.equal(hits.filter(h => h.top).length, 1);
  assert.equal(hits.filter(h => h.kind === "setting").length, 1);
});

test("an archived chat is found, and left out of the recent ones", () => {
  const chats = [{ ...entry("chat", "old trip"), archived: true }, entry("chat", "lunch")];
  assert.deepEqual(titles(rank("", index({ chats }))), ["lunch"]);
  assert.deepEqual(titles(rank("trip", index({ chats }))), ["old trip"]);
});
