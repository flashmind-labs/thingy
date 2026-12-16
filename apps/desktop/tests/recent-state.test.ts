import test from "node:test";
import assert from "node:assert/strict";
import type { ChatRow } from "../src/bar/core.ts";
import { recentChats, recentIndex } from "../src/bar/recent-state.ts";

const chat = (id: string, updated_at: number, pinned = false): ChatRow => ({ kind: "chat", id, title: id, pinned, updated_at });

test("recent chats are the latest nine chats, pins and groups aside", () => {
  const rows: ChatRow[] = [
    chat("pinned-old", 1, true),
    { kind: "group", id: "group", title: "group", pinned: false, updated_at: 500 },
    ...Array.from({ length: 10 }, (_, i) => chat(`chat-${i}`, 100 + i)),
  ];
  const recent = recentChats(rows);
  assert.deepEqual(recent.map(row => row.id), ["chat-9", "chat-8", "chat-7", "chat-6", "chat-5", "chat-4", "chat-3", "chat-2", "chat-1"]);
  // The cache stays in its own order.
  assert.equal(rows[0].id, "pinned-old");
  assert.deepEqual(recentChats([chat("a", 1), chat("b", 2)]).map(row => row.id), ["b", "a"]);
  assert.deepEqual(recentChats([]), []);
});

test("digits 1 to 9 pick a row; anything else picks none", () => {
  const key = (k: string, more: Partial<{ altKey: boolean; shiftKey: boolean }> = {}) => recentIndex({ key: k, altKey: false, shiftKey: false, ...more });
  assert.equal(key("1"), 0);
  assert.equal(key("9"), 8);
  assert.equal(key("0"), null);
  assert.equal(key("k"), null);
  assert.equal(key("10"), null);
  assert.equal(key("2", { shiftKey: true }), null);
  assert.equal(key("2", { altKey: true }), null);
});
