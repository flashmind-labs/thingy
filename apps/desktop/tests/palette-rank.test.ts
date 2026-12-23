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

test("chats go newest first, found by title or by text", () => {
  const at = (chat: Entry, updated_at: number) => ({ ...chat, updated_at });
  const chats = [at(entry("chat", "Groceries", "new"), 30), at(entry("chat", "Trip plan", "old"), 10)];
  const text = [at(entry("chat", "Hotel", "older", "...trip..."), 5), at(entry("chat", "Groceries", "new", "...trip..."), 30)];
  const hits = rank("trip", index({ chats }), text);
  assert.deepEqual(hits.map(h => h.id), ["new", "old", "older"]);
  assert.equal(hits[0].detail, "...trip...");
});

test("a chat found by title stays in a long list of newer ones found by text", () => {
  const chats = [{ ...entry("chat", "My trip", "old"), updated_at: 1 }];
  const text = Array.from({ length: 12 }, (_, i) => ({ ...entry("chat", `chat ${i}`), updated_at: 100 + i }));
  const hits = rank("trip", index({ chats }), text);
  assert.equal(hits.length, 8);
  assert.equal(hits[0].id, "chat 11");
  assert.equal(hits.at(-1)?.id, "old");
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
