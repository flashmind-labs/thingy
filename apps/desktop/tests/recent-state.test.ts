import test from "node:test";
import assert from "node:assert/strict";
import type { ChatRow } from "../src/bar/core.ts";
import { type HoldInput, type HoldState, nextHold, recentChats, recentIndex } from "../src/bar/recent-state.ts";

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

test("holding the command key alone shows the strip after the wait; anything else hides it", () => {
  const run = (inputs: HoldInput[], from: HoldState = "idle", name = "Meta") => inputs.reduce((state, input) => nextHold(state, input, name), from);
  const down = (key: string, command = true): HoldInput => ({ kind: "down", key, command });
  const up = (key: string, command = false): HoldInput => ({ kind: "up", key, command });

  assert.equal(run([down("Meta")]), "waiting");
  assert.equal(run([down("Meta"), { kind: "elapsed" }]), "shown");
  // Held down, the key repeats without starting over.
  assert.equal(run([down("Meta"), { kind: "elapsed" }, down("Meta")]), "shown");
  assert.equal(run([down("Meta"), { kind: "elapsed" }, up("Meta")]), "idle");
  // ⌘C before the wait ends: no strip, and none later in the same hold.
  assert.equal(run([down("Meta"), down("c"), { kind: "elapsed" }]), "idle");
  // A digit picks a chat and the strip goes.
  assert.equal(run([down("Meta"), { kind: "elapsed" }, down("2")]), "idle");
  // The window went away, or a release went missing: the next event without the key ends it.
  assert.equal(run([down("Meta"), { kind: "elapsed" }, { kind: "away" }]), "idle");
  assert.equal(run([{ kind: "pointer", command: false }], "shown"), "idle");
  assert.equal(run([{ kind: "pointer", command: true }], "shown"), "shown");
  assert.equal(run([up("Shift", false)], "shown"), "idle");
  assert.equal(run([up("Shift", true)], "shown"), "shown");
  assert.equal(run([{ kind: "elapsed" }]), "idle");
  // Windows holds Control.
  assert.equal(run([down("Control"), { kind: "elapsed" }], "idle", "Control"), "shown");
  assert.equal(run([down("Meta")], "idle", "Control"), "idle");
});
