import test from "node:test";
import assert from "node:assert/strict";
import { attachmentsWait, deniesCard, drain, joinQueued, route, settle, stillTakingBack, takeMessage, takeSteer, textPrompt, type Busy, type ChatQueue, type QueuedPrompt, type Reply } from "../src/chat/queue-state.ts";

const pictures = (text: string, ...pics: string[]): QueuedPrompt => ({ text, pics, files: [] });
const idle: Busy = { running: false, runId: false, approval: false, attached: false, steerable: "all" };

test("a prompt typed during a reply goes into it when the server takes that", () => {
  assert.equal(route(idle), "send");
  assert.equal(route({ ...idle, running: true, runId: true }), "steer");
  // Before the run says its id, and with an older server, it waits.
  assert.equal(route({ ...idle, running: true }), "queue");
  assert.equal(route({ ...idle, running: true, runId: true, steerable: "none" }), "queue");
});

test("a prompt typed while an approval card waits denies it and goes out at once", () => {
  // The chat's card, with no reply running: the prompt is the next message.
  const card = { ...idle, approval: true };
  assert.equal(route(card), "send");
  assert.equal(deniesCard(card, route(card)), true);
  assert.equal(route({ ...card, attached: true }), "send");
  // An agent's card in the running reply: the prompt goes into the reply.
  const agent = { ...card, running: true, runId: true };
  assert.equal(route(agent), "steer");
  assert.equal(deniesCard(agent, route(agent)), true);
  // One that has to wait in the queue leaves the card to answer.
  assert.equal(route({ ...agent, attached: true }), "steer");
  const waits: Busy = { ...agent, attached: true, steerable: "text" };
  assert.equal(route(waits), "queue");
  assert.equal(deniesCard(waits, route(waits)), false);
  // With no card, nothing is denied.
  assert.equal(deniesCard(idle, route(idle)), false);
});

test("the queue goes out as one message, oldest first", () => {
  assert.equal(joinQueued(["first", "  second\n", "", "third"].map(textPrompt)).text, "first\n\nsecond\n\nthird");
  assert.deepEqual(joinQueued([]), textPrompt(""));
  const file = { name: "a.pdf", mime: "application/pdf", size: 1, data: "" };
  assert.deepEqual(joinQueued([pictures("one", "a"), textPrompt("two"), { ...pictures("", "b", "c"), files: [file] }]),
    { text: "one\n\ntwo", pics: ["a", "b", "c"], files: [file] });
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

const queue = (list: (string | QueuedPrompt)[], over: Partial<ChatQueue> = {}): ChatQueue => ({ list: list.map(prompt => typeof prompt === "string" ? textPrompt(prompt) : prompt), sending: [], held: false, ...over });
const reply: Reply = { running: false, runId: false, approval: false, steerable: "all" };

test("a prompt queued before an approval card showed goes into the run the answer resumes", () => {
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
  q.list.push(textPrompt("also archive it"));
  assert.equal(drain(q, { ...reply, running: true, runId: true }), "steer");
  // An older server waits for the end of the reply instead.
  assert.equal(drain(q, { ...reply, running: true, runId: true, steerable: "none" }), "wait");
});

test("the queue goes out as the next message once the run really ended", () => {
  assert.equal(drain(queue(["one", "two"]), reply), "send");
  assert.equal(drain(queue(["one"], { sending: [textPrompt("two")] }), reply), "wait");
  // A reply that failed holds it until the user sends it.
  assert.equal(drain(queue(["one"], { held: true }), reply), "wait");
  assert.equal(drain(queue(["one"], { held: true }), { ...reply, running: true, runId: true }), "wait");
  assert.equal(drain(queue([]), reply), "wait");
});

test("a prompt with pictures or files goes into the reply, or waits for its end with an older server", () => {
  const running: Busy = { ...idle, running: true, runId: true, attached: true };
  assert.equal(route(running), "steer");
  assert.equal(route({ ...running, steerable: "text" }), "queue");
  assert.equal(route({ ...running, steerable: "none" }), "queue");
});

test("queued pictures go into a reply with the words around them", () => {
  const q = queue(["first", pictures("look", "a"), "last"]), limits = { attachments: 8, bytes: 10 };
  assert.equal(drain(q, { ...reply, running: true, runId: true }), "steer");
  assert.equal(attachmentsWait(q, "all"), false);
  assert.deepEqual(takeSteer(q.list, "all", limits), pictures("first\n\nlook\n\nlast", "a"));
  assert.deepEqual(q.list, []);
});

test("for a server that takes only words, queued pictures wait and the prompts after them keep their order", () => {
  const running: Reply = { ...reply, running: true, runId: true, steerable: "text" }, limits = { attachments: 8, bytes: 10 };
  const q = queue(["first", pictures("look", "a"), "last"]);
  assert.equal(attachmentsWait(q, "text"), true);
  assert.equal(drain(q, running), "steer");
  assert.deepEqual(takeSteer(q.list, "text", limits), textPrompt("first"));
  assert.equal(drain(q, running), "wait");
  assert.equal(drain(q, reply), "send");
  // A held queue waits for the user, so it holds nothing typed later back.
  assert.equal(attachmentsWait({ ...q, held: true }, "text"), false);
  assert.equal(attachmentsWait(queue(["only words"]), "text"), false);
});

test("a queue with more than one message carries goes out over several", () => {
  const limits = { attachments: 2, bytes: 10 };
  const file = (size: number): QueuedPrompt => ({ text: "", pics: [], files: [{ name: "a", mime: "", size, data: "" }] });
  const { list } = queue([pictures("one", "a", "b"), "two", pictures("three", "c"), file(6), file(6)]);
  assert.deepEqual(takeMessage(list, limits), pictures("one\n\ntwo", "a", "b"));
  const next = takeMessage(list, limits);
  assert.deepEqual([next.text, next.pics, next.files.length], ["three", ["c"], 1]);
  assert.equal(takeMessage(list, limits).files.length, 1);
  assert.deepEqual(list, []);
});
