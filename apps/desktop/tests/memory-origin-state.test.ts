import test from "node:test";
import assert from "node:assert/strict";
import { turnAt } from "../src/chat/jump-state.ts";
import { memoryOrigin } from "../src/lists/memory-origin-state.ts";

const hour = (h: number, m = 0) => Date.UTC(2026, 11, 17, h, m);

test("a memory's hour lands on the first turn sent from then on", () => {
  const times = [hour(18, 5), hour(20, 10), hour(20, 40), hour(22)];
  assert.equal(turnAt(times, hour(20)), 1);
  assert.equal(turnAt(times, hour(18)), 0);
});

test("a time after the chat lands on its last turn, and turns without a time are skipped", () => {
  assert.equal(turnAt([hour(9), null, hour(10), null], hour(23)), 2);
  assert.equal(turnAt([null, hour(9)], hour(8)), 1);
});

test("no turn with a time has nothing to land on", () => {
  assert.equal(turnAt([], hour(9)), null);
  assert.equal(turnAt([null, null], hour(9)), null);
});

test("a memory links its chat, says when the chat is gone, and has no link otherwise", () => {
  assert.deepEqual(
    memoryOrigin({ chat: "c1", chat_deleted: false, at: "2026-12-17T20:00:00Z" }),
    { kind: "chat", chat: "c1", at: hour(20) },
  );
  assert.deepEqual(memoryOrigin({ chat: "c1", chat_deleted: false, at: null }), { kind: "chat", chat: "c1", at: null });
  assert.deepEqual(memoryOrigin({ chat: "c1", chat_deleted: false, at: "soon" }), { kind: "chat", chat: "c1", at: null });
  assert.deepEqual(memoryOrigin({ chat: null, chat_deleted: true, at: null }), { kind: "deleted" });
  assert.deepEqual(memoryOrigin({ chat: null, chat_deleted: false, at: null }), { kind: "none" });
});
