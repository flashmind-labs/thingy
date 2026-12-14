import test from "node:test";
import assert from "node:assert/strict";
import { WindowHistory } from "../src/center/window-router.ts";
import type { Location } from "../src/center/state.ts";

const home: Location = { target: { chat: { session: null } } };
const chat: Location = { target: { chat: { session: "one" } } };
const memories: Location = { target: "memories" };

test("Back and Forward walk the pages visited, and a new visit clears what was ahead", () => {
  const h = new WindowHistory(); h.start(home); h.visit(home, chat); h.visit(chat, memories);
  assert.deepEqual(h.back(), chat);
  assert.deepEqual(h.back(), home);
  assert.equal(h.back(), null);
  assert.deepEqual(h.forward(), chat);
  h.visit(chat, home);
  assert.equal(h.forward(), null);
  assert.deepEqual(h.back(), chat);
});

test("reopening the same page adds no step and old history is bounded", () => {
  const h = new WindowHistory(); h.start(home); h.visit(home, home);
  assert.equal(h.back(), null);
  let current = home;
  for (let i = 0; i < 110; i++) { const next: Location = { target: { chat: { session: `chat-${i}` } } }; h.visit(current, next); current = next; }
  let count = 0;
  while (h.back()) count++;
  assert.equal(count, 100);
});

test("the router resolves the pane's path and keeps the page in its state", async () => {
  const h = new WindowHistory();
  h.start(home);
  h.visit(home, chat);
  await h.router.load();
  assert.equal(h.router.state.location.pathname, "/pane");
  assert.equal(h.router.state.matches.at(-1)?.routeId, "/pane");
  assert.deepEqual(h.history.location.state.page, chat);
});
