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
