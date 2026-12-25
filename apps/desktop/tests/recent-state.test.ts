import test from "node:test";
import assert from "node:assert/strict";
import type { ChatRow } from "../src/bar/core.ts";
import { type HoldInput, type HoldState, nextChat, nextHold, recentChats, withPin } from "../src/bar/recent-state.ts";

const chat = (id: string, updated_at: number, pinned = false): ChatRow => ({ id, title: id, pinned, updated_at, archived: false, unread: false });

test("recent chats are the latest nine chats, pins aside", () => {
  const rows: ChatRow[] = [
    chat("pinned-old", 1, true),
    ...Array.from({ length: 10 }, (_, i) => chat(`chat-${i}`, 100 + i)),
  ];
  const recent = recentChats(rows);
  assert.deepEqual(recent.map(row => row.id), ["chat-9", "chat-8", "chat-7", "chat-6", "chat-5", "chat-4", "chat-3", "chat-2", "chat-1"]);
  // The cache stays in its own order.
  assert.equal(rows[0].id, "pinned-old");
  assert.deepEqual(recentChats([chat("a", 1), chat("b", 2)]).map(row => row.id), ["b", "a"]);
  assert.deepEqual(recentChats([]), []);
  assert.deepEqual(recentChats([chat("a", 1), { ...chat("b", 2), archived: true }]).map(row => row.id), ["a"]);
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

test("Ctrl+Tab goes to the next chat in the sidebar's order, pinned first, and wraps", () => {
  const order = ["pinned-a", "pinned-b", "chat-1", "chat-2"];
  assert.equal(nextChat(order, "pinned-a"), "pinned-b");
  assert.equal(nextChat(order, "pinned-b"), "chat-1");
  assert.equal(nextChat(order, "chat-2"), "pinned-a");
  // A new chat, or one the sidebar does not list, goes to the top.
  assert.equal(nextChat(order, null), "pinned-a");
  assert.equal(nextChat(order, "older"), "pinned-a");
});

test("a pinned chat moves to the top, and back by its time when unpinned", () => {
  const rows = [chat("new", 3), chat("mid", 2), chat("old", 1), { ...chat("gone", 4), archived: true }];
  const pinned = withPin(rows, "old", true);
  assert.deepEqual(pinned.map(row => row.id), ["old", "new", "mid", "gone"]);
  assert.equal(pinned[0].pinned, true);
  assert.deepEqual(withPin(pinned, "old", false).map(row => row.id), ["new", "mid", "old", "gone"]);
  // The rows passed in stay as they were: an open list may be drawing them.
  assert.equal(rows[2].pinned, false);
});
