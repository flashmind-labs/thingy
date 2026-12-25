import test from "node:test";
import assert from "node:assert/strict";
import { leftArchived, listedChats } from "../src/center/sidebar-chats-state.ts";

const chat = (id: string, more: { pinned?: boolean; archived?: boolean; bot_id?: string } = {}) =>
  ({ id, title: id, updated_at: 0, pinned: false, archived: false, unread: false, bot_id: null, ...more });

const rows = [
  chat("plain"),
  chat("pinned", { pinned: true }),
  chat("bot", { bot_id: "b" }),
  chat("bot-pinned", { bot_id: "b", pinned: true }),
  chat("old", { archived: true }),
  chat("old-pinned", { archived: true, pinned: true }),
  chat("old-bot", { archived: true, bot_id: "b" }),
];

test("the open list has the pinned chats first, and leaves out other bot chats and archived ones", () => {
  assert.deepEqual(listedChats(rows, "open").map(c => c.id), ["pinned", "bot-pinned", "plain"]);
});

test("the archived list has every archived chat", () => {
  assert.deepEqual(listedChats(rows, "archived").map(c => c.id), ["old", "old-pinned", "old-bot"]);
});

test("the archived view closes once its last chat is restored", () => {
  assert.equal(leftArchived(rows, "archived"), "archived");
  assert.equal(leftArchived([chat("plain")], "archived"), "open");
  assert.equal(leftArchived([chat("plain")], "open"), "open");
});
