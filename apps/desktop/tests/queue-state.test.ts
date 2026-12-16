import test from "node:test";
import assert from "node:assert/strict";
import { joinQueued, requeued, route } from "../src/chat/queue-state.ts";

const idle = { running: false, runId: false, approval: false, attached: false, steerable: true };

test("a prompt typed during a reply goes into it when the server takes that", () => {
  assert.equal(route(idle), "send");
  assert.equal(route({ ...idle, running: true, runId: true }), "steer");
  // Before the run says its id, and with an older server, it waits.
  assert.equal(route({ ...idle, running: true }), "queue");
  assert.equal(route({ ...idle, running: true, runId: true, steerable: false }), "queue");
  // An approval card waits with no reply running: nothing to send into.
  assert.equal(route({ ...idle, approval: true }), "queue");
});

test("the queue goes out as one message, oldest first", () => {
  assert.equal(joinQueued(["first", "  second\n", "", "third"]), "first\n\nsecond\n\nthird");
  assert.equal(joinQueued([]), "");
});

test("only a prompt the reply took stays out of the queue", () => {
  assert.equal(requeued("taken"), false);
  for (const outcome of ["ended", "unsupported", "failed"] as const) assert.equal(requeued(outcome), true);
});
