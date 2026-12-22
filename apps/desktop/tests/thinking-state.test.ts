import test from "node:test";
import assert from "node:assert/strict";
import { adopt, choose, DEFAULT_THINKING, NO_PICKS, normalizeThinking, overrideOf, parsePicks, pickLabel, pickOf, THINKING_PICKS } from "../src/chat/thinking-state.ts";

test("a chat defaults to Settings' thinking level until overridden, and Auto is gone", () => {
  assert.equal(THINKING_PICKS.some(choice => (choice.pick as string) === "auto"), false);
  assert.equal(pickOf(NO_PICKS, "chat-a", "medium"), "medium");
  assert.equal(pickOf(NO_PICKS, null, "high"), "high");
  assert.equal(overrideOf(NO_PICKS, "chat-a"), null);

  const fixed = choose(NO_PICKS, "chat-a", "high", "medium");
  assert.equal(pickOf(fixed, "chat-a", "medium"), "high");
  assert.equal(overrideOf(fixed, "chat-a"), "high");
  assert.equal(pickOf(fixed, "chat-b", "medium"), "medium", "other chats follow Settings");

  const back = choose(fixed, "chat-a", "medium", "medium");
  assert.equal(pickOf(back, "chat-a", "medium"), "medium");
  assert.deepEqual(back.chats, {}, "picking Settings' default clears the chat override");
});

test("a new chat keeps the level picked before it began, and the next starts on Settings' default", () => {
  const picked = choose(NO_PICKS, null, "off", "low");
  assert.equal(pickOf(picked, null, "low"), "off");

  const begun = adopt(picked, "chat-new");
  assert.equal(pickOf(begun, "chat-new", "low"), "off");
  assert.equal(pickOf(begun, null, "low"), "low");
  assert.equal(adopt(NO_PICKS, "chat-new"), NO_PICKS, "nothing picked leaves the picks as they are");
});

test("stored picks are read back, and anything else is none", () => {
  const picks = adopt(choose(choose(NO_PICKS, "chat-a", "low", "medium"), null, "high", "medium"), "chat-b");
  assert.deepEqual(parsePicks(JSON.stringify(picks)), picks);
  assert.deepEqual(parsePicks(null), NO_PICKS);
  assert.deepEqual(parsePicks("not json"), NO_PICKS);
  assert.deepEqual(parsePicks(JSON.stringify({ chats: { a: "max" }, fresh: null })), NO_PICKS);
});

test("normalizeThinking maps server reasoning levels onto composer levels", () => {
  assert.equal(normalizeThinking(null), DEFAULT_THINKING);
  assert.equal(normalizeThinking("off"), "off");
  assert.equal(normalizeThinking("minimal"), "low");
  assert.equal(normalizeThinking("medium"), "medium");
  assert.equal(normalizeThinking("xhigh"), "high");
  assert.equal(normalizeThinking("max"), "high");
  assert.equal(pickLabel("medium"), "Medium");
});
