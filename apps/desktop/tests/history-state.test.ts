import test from "node:test";
import assert from "node:assert/strict";
import { chatGone, savedAt, windowStart } from "../src/chat/history-state.ts";

const roles = ["user", "assistant", "user", "assistant", "approval", "scheduled", "assistant", "user", "assistant"];

test("a long chat draws from the start of its last prompts", () => {
  assert.equal(windowStart(roles, 1), 7);
  assert.equal(windowStart(roles, 2), 5);
  assert.equal(windowStart(roles, 3), 2);
});

test("a short chat draws whole", () => {
  assert.equal(windowStart(roles, 4), 0);
  assert.equal(windowStart(roles, 40), 0);
  assert.equal(windowStart([], 40), 0);
});

test("only the server's not found counts as a chat it does not have", () => {
  assert.equal(chatGone("not found"), true);
  assert.equal(chatGone(new Error("not found")), false);
  assert.equal(chatGone("no server"), false);
  assert.equal(chatGone("Sign-in not found in the list"), false);
});

test("a prompt sent just now is found by its words, after the prompts before it", () => {
  const saved = [{ at: 1, text: "go" }, { at: 2, text: "move it" }, { at: 3, text: "go" }];

  assert.equal(savedAt(saved, [{ at: 1, text: "go" }, { at: 2, text: "move it" }], 1), 2);
  assert.equal(savedAt(saved, [{ at: 1, text: "go" }, { at: null, text: "move it" }, { at: null, text: " go " }], 2), 3);
});

test("a prompt the server never kept is not taken for an older one with its words", () => {
  const saved = [{ at: 1, text: "go" }, { at: 2, text: "move it" }];

  assert.equal(savedAt(saved, [{ at: 1, text: "go" }, { at: 2, text: "move it" }, { at: null, text: "go" }], 2), null);
  assert.equal(savedAt(saved, [{ at: null, text: "go" }, { at: null, text: "go" }], 1), null);
});
