import test from "node:test";
import assert from "node:assert/strict";
import { adopt, choose, levelOf, NO_PICKS, parsePicks, pickLabel, pickOf } from "../src/chat/thinking-state.ts";

test("a chat thinks on Auto until a level is fixed for it", () => {
  assert.equal(pickOf(NO_PICKS, "chat-a"), "auto");
  assert.equal(pickOf(NO_PICKS, null), "auto");
  assert.equal(levelOf("auto"), null);

  const fixed = choose(NO_PICKS, "chat-a", "high");
  assert.equal(pickOf(fixed, "chat-a"), "high");
  assert.equal(levelOf(pickOf(fixed, "chat-a")), "high");
  assert.equal(pickOf(fixed, "chat-b"), "auto", "other chats keep Auto");

  const back = choose(fixed, "chat-a", "auto");
  assert.equal(pickOf(back, "chat-a"), "auto");
  assert.deepEqual(back.chats, {}, "Auto forgets the chat's level");
});

test("a new chat keeps the level picked before it began, and the next starts on Auto", () => {
  const picked = choose(NO_PICKS, null, "off");
  assert.equal(pickOf(picked, null), "off");

  const begun = adopt(picked, "chat-new");
  assert.equal(pickOf(begun, "chat-new"), "off");
  assert.equal(pickOf(begun, null), "auto");
  assert.equal(adopt(NO_PICKS, "chat-new"), NO_PICKS, "nothing picked leaves the picks as they are");
});

test("stored picks are read back, and anything else is none", () => {
  const picks = adopt(choose(choose(NO_PICKS, "chat-a", "low"), null, "medium"), "chat-b");
  assert.deepEqual(parsePicks(JSON.stringify(picks)), picks);
  assert.deepEqual(parsePicks(null), NO_PICKS);
  assert.deepEqual(parsePicks("not json"), NO_PICKS);
  assert.deepEqual(parsePicks(JSON.stringify({ chats: { a: "max" }, fresh: null })), NO_PICKS);
});

test("each pick has its label", () => {
  assert.equal(pickLabel("auto"), "Auto");
  assert.equal(pickLabel("medium"), "Medium");
});
