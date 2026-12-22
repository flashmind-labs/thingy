import { answers, bar, calls, runFrames } from "./chat-dom-env.ts";
import test from "node:test";
import assert from "node:assert/strict";
import { turnState } from "../src/chat/turn-state.ts";
import { newTurn } from "../src/chat/turns.ts";
import { turnElement, turnsOf, viewOf, type Turn } from "../src/chat/transcript.ts";
import { body, renderChat } from "../src/chat/chat.ts";
import { follow, send, startRun, stop, type BarEvent } from "../src/chat/runs.ts";
import { queued, S } from "../src/bar/core.ts";
import { canSteer, popQueued, sendNow } from "../src/chat/queue.ts";
import { textPrompt } from "../src/chat/queue-state.ts";
import { attached } from "../src/chat/attach.ts";

globalThis.getComputedStyle = window.getComputedStyle.bind(window);

const SESSION = "00000000-0000-4000-8000-000000000003";
const settle = () => new Promise(resolve => setImmediate(resolve));
/// Past the bar's next turn of the event loop, where the queue goes out.
const later = () => new Promise(resolve => setTimeout(resolve, 5));

/// A reply running in the open chat, and a way to stream its events.
function running(prompt: string) {
  for (const cmd of ["session_agents", "session_files", "session_sources", "list_questions"]) answers[cmd] = [];
  S.link = "linked";
  S.view = "chat";
  S.session = SESSION;
  queued.clear();
  renderChat();
  const turn = newTurn(prompt);
  turnState(turn).user = true;
  startRun(SESSION, turn, null);
  const events = follow(SESSION, turn);
  const emit = (ev: BarEvent) => events.onmessage(ev);
  emit({ kind: "started", run_id: "run-1", session_id: SESSION });
  return { turn, emit };
}

const said = (turn: Turn) => turnElement(turn)?.textContent ?? "";
const sent = () => calls.filter(call => call.cmd === "send_prompt").map(call => (call.args as { message: string }).message);

test("a prompt typed during a reply goes into it and shows before the rest of the reply", async () => {
  const { turn, emit } = running("Plan my trip");
  emit({ kind: "text", segment: 0, html: "<p>Looking at trains.</p>" });
  runFrames();

  answers.steer_run = "taken";
  calls.length = 0;
  await send("Only after 9am");
  await settle();
  assert.deepEqual(calls.find(call => call.cmd === "steer_run")?.args, { runId: "run-1", message: "Only after 9am" });
  assert.deepEqual(sent(), [], "nothing is sent as a prompt of its own");
  assert.equal(turnState(turn).stopped, false, "the reply was not stopped");

  const turns = turnsOf(body()!);
  const next = turns.at(-1)!;
  assert.notEqual(next, turn);
  assert.equal(viewOf(next).steered, true);
  assert.match(said(next), /Only after 9am/);
  assert.match(said(next), /Sent during the reply/);

  // The model goes on in the same piece of text: only what came after shows.
  emit({ kind: "text", segment: 0, html: "<p>Looking at trains.</p>\n<p>The 9:40 works.</p>" });
  emit({ kind: "finished", status: "completed" });
  runFrames();
  assert.match(said(turn), /Looking at trains\./);
  assert.doesNotMatch(said(turn), /9:40/);
  assert.match(said(next), /The 9:40 works\./);
  assert.doesNotMatch(said(next), /Looking at trains/);
  assert.equal(turnState(next).done, true);
  delete answers.steer_run;
});

test("the steps before a prompt sent into a reply stay open with the turn they ran in", async () => {
  const { turn, emit } = running("Move the repo");
  emit({ kind: "tool_started", call_id: "call-1", name: "mac_run_command", description: "Listing folders", parent: null });
  emit({ kind: "tool_result", call_id: "call-1", name: "mac_run_command", success: true } as BarEvent);
  runFrames();

  answers.steer_run = "taken";
  await send("Into tech instead");
  await settle();
  const next = turnsOf(body()!).at(-1)!;
  emit({ kind: "tool_started", call_id: "call-2", name: "mac_run_command", description: "Moving it", parent: null });
  emit({ kind: "tool_result", call_id: "call-2", name: "mac_run_command", success: true } as BarEvent);
  runFrames();

  assert.match(said(turn), /Listing\s*folders/, "the first call stays with its turn, shown");
  assert.doesNotMatch(said(turn), /Mov(ing|ed)\s*it/);
  assert.match(said(next), /Mov(ing|ed)\s*it/);
  emit({ kind: "finished", status: "completed" });
  delete answers.steer_run;
});

test("a prompt the reply took as it ended is not sent again", async () => {
  const { emit } = running("Find a recipe");
  let answer: (value: string) => void = () => {};
  answers.steer_run = new Promise<string>(resolve => { answer = resolve; });
  calls.length = 0;
  const steering = send("Vegetarian please");
  await settle();
  assert.equal(calls.filter(call => call.cmd === "steer_run").length, 1);
  emit({ kind: "finished", status: "completed" });
  answer("taken");
  await steering;
  await later();
  assert.deepEqual(sent(), [], "the server already has it");
  assert.equal(queued.has(SESSION), false);
  delete answers.steer_run;
});

test("prompts the reply did not take go out together once it ends", async () => {
  const { emit } = running("Summarise my inbox");
  answers.steer_run = "ended";
  calls.length = 0;
  await send("Skip newsletters");
  await send("And flag anything from my boss");
  await settle();
  assert.deepEqual(queued.get(SESSION)?.list, ["Skip newsletters", "And flag anything from my boss"].map(textPrompt));
  assert.deepEqual(sent(), []);

  emit({ kind: "finished", status: "completed" });
  await later();
  await settle();
  assert.deepEqual(sent(), ["Skip newsletters\n\nAnd flag anything from my boss"], "one message, not one by one");
  assert.equal(queued.has(SESSION), false);
  delete answers.steer_run;
});

test("stopping by hand sends the whole queue at once", async () => {
  running("Book a table");
  queued.set(SESSION, { list: ["for four", "near the office"].map(textPrompt), sending: [], held: false });
  calls.length = 0;
  stop();
  await later();
  await settle();
  assert.deepEqual(sent(), ["for four\n\nnear the office"]);
});

test("stopping by hand releases a prompt waiting to steer and sends it next", async () => {
  running("Build the binary");
  calls.length = 0;
  const steer = await sentInto("sec then");
  assert.match(sendingRow("sec then")?.textContent ?? "", /at the reply's next step/);

  answers.drop_steer = "dropped";
  stop();
  await settle();
  assert.deepEqual(calls.find(call => call.cmd === "cancel_run")?.args, { runId: "run-1" });
  assert.deepEqual(calls.find(call => call.cmd === "drop_steer")?.args, { runId: "run-1", message: "sec then" });
  assert.doesNotMatch(sendingRow("sec then")?.textContent ?? "", /at the reply's next step/);

  await steer.answer("ended");
  await settle();
  assert.deepEqual(sent(), ["sec then"]);
  assert.equal(queued.has(SESSION), false);
  delete answers.steer_run;
  delete answers.drop_steer;
});

test("a stopped reply keeps what it showed: its steps, open, and its text", async () => {
  const { turn, emit } = running("Check the weather");
  emit({ kind: "reasoning", delta: "Looking it up" });
  emit({ kind: "tool_started", call_id: "call-1", name: "web_search", description: "Searching", parent: null });
  emit({ kind: "tool_result", call_id: "call-1", name: "web_search", success: true } as BarEvent);
  emit({ kind: "text", segment: 0, html: "<p>So far it looks</p>" });
  stop();
  runFrames();
  const element = turnElement(turn)!;
  assert.match(element.querySelector(".dcoderturn button")?.textContent ?? "", /Made 1 web request/);
  assert.match(element.textContent ?? "", /So far it looks/);
  assert.match(element.querySelector(".dstopped")?.textContent ?? "", /Stopped/);
  // Its steps start open, and fold like a finished turn's.
  assert.ok(element.querySelector(".tool.step"), "the steps still show");
  assert.match(element.textContent ?? "", /Looking it up/);
  (element.querySelector(".dcoderturn button") as HTMLButtonElement).click();
  assert.equal(turnElement(turn)!.querySelector(".tool.step"), null, "the steps fold");
});

/// A prompt sent into the running reply that the server holds until `answer`.
async function sentInto(text: string) {
  let answer: (value: string) => void = () => {};
  answers.steer_run = new Promise<string>(resolve => { answer = resolve; });
  const steering = send(text);
  await settle();
  return { steering, answer: async (value: string) => { answer(value); await steering; await later(); } };
}

const sendingRow = (text: string) => [...bar.querySelectorAll("#queue .it.sending")].find(row => row.textContent?.includes(text)) ?? null;
const ask = () => bar.querySelector("#ask") as unknown as HTMLTextAreaElement;

test("x takes back a prompt the reply has not read, and it is not sent when the reply ends", async () => {
  const { emit } = running("Draft the email");
  calls.length = 0;
  const steer = await sentInto("Make it shorter");
  const row = sendingRow("Make it shorter");
  assert.ok(row, "it shows as sending");

  answers.drop_steer = "dropped";
  (row.querySelector('button[aria-label="Take back"]') as HTMLButtonElement).click();
  await settle();
  assert.deepEqual(calls.find(call => call.cmd === "drop_steer")?.args, { runId: "run-1", message: "Make it shorter" });
  // The server answers the prompt it dropped `ended`.
  await steer.answer("ended");
  assert.equal(sendingRow("Make it shorter"), null);
  assert.equal(queued.has(SESSION), false, "it is not queued again");

  emit({ kind: "finished", status: "completed" });
  await later();
  await settle();
  assert.deepEqual(sent(), [], "nothing goes out once the reply ends");
  delete answers.steer_run;
  delete answers.drop_steer;
});

test("Edit and Up take a prompt the reply has not read back into the field", async () => {
  const { emit } = running("Plan the week");
  answers.drop_steer = "dropped";
  const first = await sentInto("Skip Friday");
  (sendingRow("Skip Friday")!.querySelector('button[data-act="edit"]') as HTMLButtonElement).click();
  await settle();
  await first.answer("ended");
  assert.equal(ask().value, "Skip Friday");

  ask().value = "";
  const second = await sentInto("Add the gym");
  assert.equal(popQueued(), true, "Up with an empty field takes it back");
  await settle();
  await second.answer("ended");
  assert.equal(ask().value, "Add the gym");
  assert.equal(popQueued(), false, "nothing else waits");

  emit({ kind: "finished", status: "completed" });
  await later();
  assert.deepEqual(sent(), []);
  ask().value = "";
  delete answers.steer_run;
  delete answers.drop_steer;
});

test("a prompt the reply already read stays when taken back too late", async () => {
  const { emit } = running("Book the hotel");
  const steer = await sentInto("Near the station");
  answers.drop_steer = "missed";
  (sendingRow("Near the station")!.querySelector('button[aria-label="Take back"]') as HTMLButtonElement).click();
  await settle();
  await steer.answer("taken");
  assert.match(said(turnsOf(body()!).at(-1)!), /Near the station/, "it shows as sent into the reply");
  assert.match(bar.textContent ?? "", /already went into the reply/);
  emit({ kind: "finished", status: "completed" });
  delete answers.steer_run;
  delete answers.drop_steer;
});

test("a server that cannot take a prompt back leaves it to go into the reply", async () => {
  const { emit } = running("Find a plumber");
  calls.length = 0;
  const steer = await sentInto("Open on Sunday");
  answers.drop_steer = "unsupported";
  (sendingRow("Open on Sunday")!.querySelector('button[aria-label="Take back"]') as HTMLButtonElement).click();
  await settle();
  await steer.answer("ended");
  assert.deepEqual(queued.get(SESSION)?.list, ["Open on Sunday"].map(textPrompt), "it waits for the end of the reply as before");
  emit({ kind: "finished", status: "completed" });
  await later();
  await settle();
  assert.deepEqual(sent(), ["Open on Sunday"]);
  delete answers.steer_run;
  delete answers.drop_steer;
});

test("a call's result that comes after a prompt sent into the reply finishes the call where it shows", async () => {
  const { turn, emit } = running("Find my employment contract");
  emit({ kind: "tool_started", call_id: "call-1", name: "mac_run_command", description: "Searching Documents", parent: null });
  runFrames();

  // The server takes the prompt once the call ends, but its answer can come before the call's result.
  answers.steer_run = "taken";
  await send("Look in Downloads too");
  await settle();
  const next = turnsOf(body()!).at(-1)!;
  assert.notEqual(next, turn);
  emit({ kind: "tool_result", call_id: "call-1", name: "mac_run_command", success: true } as BarEvent);
  runFrames();

  const element = turnElement(turn)!;
  assert.equal(!!element.querySelector(".dspin"), false, "the call no longer shows as running");
  assert.ok(!!element.querySelector(".dok"), "the call shows as done");
  assert.equal(!!turnElement(next)?.querySelector(".tool.step"), false, "the call stays with its own turn");
  emit({ kind: "finished", status: "completed" });
  delete answers.steer_run;
});

test("a call that never ended before a prompt sent into the reply stops with the reply", async () => {
  const { turn, emit } = running("Find my employment contract");
  emit({ kind: "tool_started", call_id: "call-1", name: "mac_run_command", description: "Searching Documents", parent: null });
  answers.steer_run = "taken";
  await send("Look in Downloads too");
  await settle();
  emit({ kind: "finished", status: "cancelled" });
  runFrames();
  assert.equal(!!turnElement(turn)!.querySelector(".dspin"), false, "nothing of the reply spins once it ended");
  delete answers.steer_run;
});

test("two prompts sent into a reply at once leave no empty turn with a heading", async () => {
  const { turn, emit } = running("Find my employment contract");
  emit({ kind: "tool_started", call_id: "call-1", name: "mac_run_command", description: "Searching Documents", parent: null });
  emit({ kind: "tool_result", call_id: "call-1", name: "mac_run_command", success: true } as BarEvent);
  runFrames();

  answers.steer_run = "taken";
  await Promise.all([send("Look in Downloads too"), send("And on the Desktop")]);
  await settle();
  const turns = turnsOf(body()!);
  const [first, second] = turns.slice(-2);
  assert.notEqual(first, turn);
  assert.match(said(first!), /Look in Downloads too/);
  assert.match(said(second!), /And on the Desktop/);
  emit({ kind: "tool_started", call_id: "call-2", name: "mac_run_command", description: "Searching Downloads", parent: null });
  emit({ kind: "tool_result", call_id: "call-2", name: "mac_run_command", success: true } as BarEvent);
  emit({ kind: "text", segment: 1, html: "<p>Found it.</p>" });
  emit({ kind: "finished", status: "completed" });
  runFrames();

  assert.equal(!!turnElement(first!)?.querySelector(".dcoderturn"), false, "no heading over nothing done");
  assert.doesNotMatch(said(first!), /Worked/);
  assert.match(turnElement(second!)?.querySelector(".dcoderturn button")?.textContent ?? "", /Ran 1 command/);
  delete answers.steer_run;
});


/// The last prompt sent, with its pictures.
const lastSent = () => {
  const { message, images } = calls.findLast(call => call.cmd === "send_prompt")!.args as { message: string; images: string[] };
  return { message, images };
};

const FARE = { name: "rules.txt", mime: "text/plain", size: 6, data: "cnVsZXM=" };

/// Sends `text` into the reply with a picture and a file.
async function sendFare(text: string) {
  attached.pics = ["data:fares"];
  attached.files = [FARE];
  void send(text);
  await settle();
}

const steers = () => calls.filter(call => call.cmd === "steer_run_with").map(call => call.args as { steerId: string });

test("pictures and files go into the reply with their words and show there", async () => {
  const { turn, emit } = running("Find flights");
  answers.steer_run_with = "taken";
  calls.length = 0;
  await sendFare("Dubai to London is cheaper");
  assert.deepEqual(attached.pics, [], "the prompt is free for the next one");
  assert.partialDeepStrictEqual(steers(), [{ runId: "run-1", message: "Dubai to London is cheaper", images: ["data:fares"], files: [{ name: "rules.txt", mime: "text/plain", data: "cnVsZXM=" }] }]);
  assert.equal(turnState(turn).stopped, false);
  assert.deepEqual(sent(), []);

  const next = turnsOf(body()!).at(-1)!;
  assert.notEqual(next, turn);
  assert.equal(viewOf(next).steered, true);
  assert.deepEqual(viewOf(next).pictures, [{ url: "data:fares" }]);
  assert.equal(viewOf(next).files?.[0].name, "rules.txt");
  assert.equal(queued.has(SESSION), false);
  emit({ kind: "finished", status: "completed" });
  delete answers.steer_run_with;
});

test("a picture taken back before the reply reads it returns to the prompt, by its own id", async () => {
  const { emit } = running("Find flights");
  const taking: ((value: string) => void)[] = [];
  Object.defineProperty(answers, "steer_run_with", { configurable: true, enumerable: true, get: () => new Promise<string>(resolve => taking.push(resolve)) });
  answers.drop_steer_with = "dropped";
  calls.length = 0;
  await sendFare("");
  await sendFare("");
  assert.equal(bar.querySelectorAll("#queue .it.sending .qpic").length, 2);

  assert.equal(popQueued(), true, "Up with an empty field takes the last one back");
  await settle();
  assert.deepEqual(calls.find(call => call.cmd === "drop_steer_with")?.args, { runId: "run-1", steerId: steers()[1].steerId });
  taking[1]("ended");
  await settle();
  assert.deepEqual(attached.pics, ["data:fares"]);
  assert.deepEqual(attached.files, [FARE]);
  assert.equal(bar.querySelectorAll("#queue .it.sending").length, 1, "the other one still waits");

  attached.pics = [];
  attached.files = [];
  taking[0]("taken");
  await settle();
  emit({ kind: "finished", status: "completed" });
  delete answers.steer_run_with;
  delete answers.drop_steer_with;
});

// From here on: an older server is remembered for the rest of the run of the app.
test("a server that takes only words leaves pictures to the end of the reply", async () => {
  const { emit } = running("Find flights");
  answers.steer_run_with = "unsupported";
  calls.length = 0;
  await sendFare("Dubai to London is cheaper");
  assert.equal(canSteer(), "text", "words still go into the reply");
  assert.equal(bar.querySelector("#queue .qpic")?.getAttribute("src"), "data:fares");
  // Words typed after it do not overtake it, and the next picture is not asked about.
  await send("Use that one");
  attached.pics = ["data:other"];
  await send("Or this");
  assert.equal(steers().length, 1);
  assert.equal(calls.some(call => call.cmd === "steer_run" || call.cmd === "send_prompt"), false);

  // What is typed and attached as the queue goes out stays in the prompt.
  ask().value = "Also";
  attached.pics = ["data:draft"];
  emit({ kind: "finished", status: "completed" });
  await later();
  await settle();
  assert.deepEqual(lastSent(), { message: "Dubai to London is cheaper\n\nUse that one\n\nOr this", images: ["data:fares", "data:other"] });
  assert.equal(ask().value, "Also");
  assert.deepEqual(attached.pics, ["data:draft"]);
  assert.equal(queued.has(SESSION), false);
  attached.pics = [];
  ask().value = "";
  delete answers.steer_run_with;
});

test("sending a queued picture now stops a reply that takes only words", async () => {
  const { turn } = running("Find flights");
  assert.equal(canSteer(), "text");
  calls.length = 0;
  attached.pics = ["data:fares"];
  await send("");
  sendNow(0);
  await later();
  await settle();
  assert.equal(turnState(turn).stopped, true);
  assert.equal(calls.some(call => call.cmd === "steer_run" || call.cmd === "steer_run_with"), false);
  assert.deepEqual(lastSent(), { message: "What is this?", images: ["data:fares"] });
  assert.equal(sent().length, 1);
  assert.equal(queued.has(SESSION), false);
});

test("with an older server, prompts wait in the queue and go out as one", async () => {
  const { emit } = running("Find a flight");
  answers.steer_run = "unsupported";
  calls.length = 0;
  await send("Direct only");
  await settle();
  await send("Under 300 euros");
  await settle();
  assert.equal(calls.filter(call => call.cmd === "steer_run").length, 1, "it asks only once");
  assert.deepEqual(queued.get(SESSION)?.list, ["Direct only", "Under 300 euros"].map(textPrompt));
  assert.match(bar.querySelector(".dhints")!.textContent!, /queue/);

  emit({ kind: "finished", status: "completed" });
  await later();
  await settle();
  assert.deepEqual(sent(), ["Direct only\n\nUnder 300 euros"]);
  delete answers.steer_run;
});
