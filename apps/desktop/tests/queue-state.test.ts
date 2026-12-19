import test from "node:test";
import assert from "node:assert/strict";
import { drain, joinQueued, route, settle, stillTakingBack, type ChatQueue } from "../src/chat/queue-state.ts";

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
  assert.equal(settle("taken", "keep"), "shown");
  for (const outcome of ["ended", "unsupported", "failed"] as const) assert.equal(settle(outcome, "keep"), "requeued");
});

test("a prompt taken back before the reply read it is gone, or back in the field", () => {
  for (const outcome of ["ended", "unsupported", "failed"] as const) {
    assert.equal(settle(outcome, "remove"), "removed");
    assert.equal(settle(outcome, "edit"), "edited");
  }
  // Too late: the reply has it, so it shows.
  assert.equal(settle("taken", "remove"), "shown");
  assert.equal(settle("taken", "edit"), "shown");
  // A server that dropped it, or had none waiting, leaves it to the prompt's own answer.
  assert.equal(stillTakingBack("dropped"), true);
  assert.equal(stillTakingBack("missed"), true);
  assert.equal(stillTakingBack("unsupported"), false);
  assert.equal(stillTakingBack("failed"), false);
});

const queue = (list: string[], over: Partial<ChatQueue> = {}): ChatQueue => ({ list, sending: [], held: false, ...over });
const reply = { running: false, runId: false, approval: false, steerable: true };

test("a prompt typed while an approval waits goes into the run the answer resumes", () => {
  const q = queue(["and the other mail too"]);
  assert.equal(drain(q, { ...reply, approval: true }), "wait");
  // Answered: the run runs again before it says its id.
  assert.equal(drain(q, { ...reply, running: true }), "wait");
  assert.equal(drain(q, { ...reply, running: true, runId: true }), "steer");
});

test("a prompt the reply did not take tries again when the run carries on", () => {
  const q = queue([]);
  // Sent into the run, which answered `ended`: it goes back in the queue.
  assert.equal(settle("ended", "keep"), "requeued");
  q.list.push("also archive it");
  assert.equal(drain(q, { ...reply, running: true, runId: true }), "steer");
  // An older server waits for the end of the reply instead.
  assert.equal(drain(q, { ...reply, running: true, runId: true, steerable: false }), "wait");
});

test("the queue goes out as the next message once the run really ended", () => {
  assert.equal(drain(queue(["one", "two"]), reply), "send");
  assert.equal(drain(queue(["one"], { sending: ["two"] }), reply), "wait");
  // A reply that failed holds it until the user sends it.
  assert.equal(drain(queue(["one"], { held: true }), reply), "wait");
  assert.equal(drain(queue(["one"], { held: true }), { ...reply, running: true, runId: true }), "wait");
  assert.equal(drain(queue([]), reply), "wait");
});

test("a prompt with pictures or files waits for the reply to end", () => {
  assert.equal(route({ ...idle, running: true, runId: true, attached: true }), "queue");
  assert.equal(route({ ...idle, approval: true, attached: true }), "queue");
});
