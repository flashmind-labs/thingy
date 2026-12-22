import { answers, bar, calls, removed, runFrames } from "./chat-dom-env.ts";
import test from "node:test";
import assert from "node:assert/strict";
import { turnState } from "../src/chat/turn-state.ts";
import { askText, newTurn } from "../src/chat/turns.ts";
import { turnElement, turnsOf, type Turn } from "../src/chat/transcript.ts";
import { body } from "../src/chat/chat.ts";
import { follow, startRun, stop } from "../src/chat/runs.ts";
import type { BarEvent } from "../src/chat/runs.ts";
import { S } from "../src/bar/core.ts";
import { heard } from "../src/bar/live.ts";
import { refreshSession } from "../src/chat/history.ts";
import type { HistoryTurn } from "../src/chat/history.ts";

/// The element a turn on screen draws into.
const el = (turn: Turn) => { const element = turnElement(turn); assert.ok(element, "the turn is not on screen"); return element; };

const SESSION = "00000000-0000-4000-8000-000000000001";
const PROMPT = "Will it rain tomorrow?";
const prompt: HistoryTurn = { role: "user", text: PROMPT, html: `<p>${PROMPT}</p>`, at: 1, images: [], model: "", thinking: "" };
const answered: HistoryTurn = {
  role: "assistant", at: 2,
  steps: [{ kind: "tool", name: "show_cards", label: "Showing the forecast", success: true, route: null, shown: null, file: null, images: [], products: null, cards: '<div class="dprods"><div class="dprod">Forecast</div></div>', chart: null, choice: null, agent: null, output: "", arguments: null }, { kind: "text", html: "<p>No rain tomorrow, 21 degrees.</p>" }],
  replies: ["And the weekend?", "What about Paris?"],
  model: "",
  cut_short: false,
  stopped: null,
};

test("a reply stays the same element from its stream through the chat's redraws", async t => {
  t.mock.timers.enable({ apis: ["setTimeout", "setInterval"] });
  for (const cmd of ["session_agents", "session_files", "session_sources", "list_questions"]) answers[cmd] = [];
  S.view = "chat";
  S.session = SESSION;
  bar.innerHTML = '<div class="dbody" id="body"></div><div class="dhints"></div>';

  const turn = newTurn(PROMPT);
  turnState(turn).user = true;
  startRun(SESSION, turn, null);
  const events = follow(SESSION, turn);
  const send = (ev: BarEvent) => events.onmessage(ev);
  send({ kind: "started", run_id: "run-1", session_id: SESSION });
  // Until words come it thinks, as a coding agent's turn does.
  assert.ok(el(turn).querySelector(".tools .dthink.live"), "no Thinking row while it waits");
  send({ kind: "text", segment: 0, html: "<p>No rain</p>" });
  runFrames();
  assert.equal(el(turn).querySelector(".tools .dthink.live"), null, "Thinking stayed once the answer came");
  send({ kind: "text", segment: 0, html: "<p>No rain tomorrow.</p>" });
  runFrames();
  const reply = el(turn).querySelector(".dcoderen.agent")!;
  send({ kind: "finished", status: "completed" });
  assert.equal(reply.querySelector("p")?.outerHTML, "<p>No rain tomorrow.</p>");

  // The first notice comes before this computer's copy has the reply.
  answers.open_session = [prompt];
  await refreshSession(SESSION);
  assert.ok(reply.isConnected, "the reply left the chat while the copy caught up");
  assert.equal(reply.querySelector("p")?.outerHTML, "<p>No rain tomorrow.</p>");

  // Then the copy has it, with its follow-ups and cards.
  answers.open_session = [prompt, answered];
  await refreshSession(SESSION);
  const turns = body()!.querySelectorAll(".turn");
  assert.equal(turns.length, 1);
  assert.equal(turns[0], el(turn), "the turn was drawn again");
  assert.equal(el(turn).querySelector(".dcoderen.agent"), reply, "the reply was drawn again");
  assert.equal(reply.querySelector("p")?.outerHTML, "<p>No rain tomorrow, 21 degrees.</p>");
  assert.deepEqual([...el(turn).querySelectorAll(".dreplies button")].map(b => b.textContent), ["And the weekend?", "What about Paris?"]);
  assert.ok(el(turn).querySelector(".dprod"), "the cards were not added");
  assert.ok(!removed.has(el(turn)) && !removed.has(reply), "the reply was taken out of the page");
  assert.ok(!el(turn).querySelector(".dcoderen.user") || !removed.has(el(turn).querySelector(".dcoderen.user")!), "the prompt was taken out of the page");
});

test("a chat drawn from the server keeps its elements when it is drawn again", async () => {
  for (const cmd of ["session_agents", "session_files", "session_sources", "list_questions"]) answers[cmd] = [];
  S.view = "chat";
  S.session = SESSION;
  bar.innerHTML = '<div class="dbody" id="body"></div><div class="dhints"></div>';
  const later: HistoryTurn = { ...prompt, text: "And the weekend?", html: "<p>And the weekend?</p>", at: 2 };
  answers.open_session = [prompt, answered, later];
  await refreshSession(SESSION);
  const turns = [...body()!.querySelectorAll(".turn")];
  assert.deepEqual(turns.map(t => t.querySelector(".dcoderen.user > .said")?.textContent), [PROMPT, "And the weekend?"]);
  const reply = turns[0].querySelector(".dcoderen.agent")!;

  // The second prompt was rerun away.
  answers.open_session = [prompt, answered];
  await refreshSession(SESSION);
  assert.deepEqual([...body()!.querySelectorAll(".turn")], [turns[0]]);
  assert.equal(turns[0].querySelector(".dcoderen.agent"), reply);
  assert.ok(!removed.has(reply));
});

test("a stream's text is drawn once a frame, and all of it when the run ends", () => {
  S.view = "chat";
  S.session = SESSION;
  bar.innerHTML = '<div class="dbody" id="body"></div><div class="dhints"></div>';
  const turn = newTurn(PROMPT);
  startRun(SESSION, turn, null);
  const events = follow(SESSION, turn);
  events.onmessage({ kind: "text", segment: 0, html: "<p>No</p>" });
  events.onmessage({ kind: "text", segment: 0, html: "<p>No rain</p>" });
  assert.equal(el(turn).querySelector(".dcoderen.agent"), null, "drawn before the frame");
  runFrames();
  assert.equal(el(turn).querySelector(".dcoderen.agent p")?.outerHTML, "<p>No rain</p>");
  // The run ends between frames: nothing waits for the next one.
  events.onmessage({ kind: "text", segment: 0, html: "<p>No rain tomorrow.</p>" });
  events.onmessage({ kind: "finished", status: "completed" });
  assert.equal(el(turn).querySelector(".dcoderen.agent p")?.outerHTML, "<p>No rain tomorrow.</p>");
});


test("text waiting for its frame stays before a thought that follows it", () => {
  S.view = "chat";
  S.session = SESSION;
  bar.innerHTML = '<div class="dbody" id="body"></div><div class="dhints"></div>';
  const turn = newTurn(PROMPT);
  startRun(SESSION, turn, null);
  const events = follow(SESSION, turn);
  events.onmessage({ kind: "reasoning", delta: "Looking." });
  events.onmessage({ kind: "text", segment: 0, html: "<p>Progress so far.</p>" });
  events.onmessage({ kind: "reasoning", delta: "Checking again." });
  events.onmessage({ kind: "text", segment: 1, html: "<p>Done.</p>" });
  runFrames();
  assert.deepEqual(turnState(turn).steps.map(step => step.kind), ["thinking", "text", "thinking", "text"]);
  const texts = Array.from(el(turn).querySelectorAll(".dcoderen.agent"), reply => reply.textContent);
  assert.deepEqual(texts, ["Progress so far.", "Done."]);
  events.onmessage({ kind: "finished", status: "completed" });
});

test("an unchanged history snapshot does not set the reply's markup again", async () => {
  for (const cmd of ["session_agents", "session_files", "session_sources", "list_questions"]) answers[cmd] = [];
  S.view = "chat";
  S.session = SESSION;
  bar.innerHTML = '<div class="dbody" id="body"></div><div class="dhints"></div>';
  answers.open_session = [prompt, answered];
  await refreshSession(SESSION);
  const kept = body()!.querySelector(".dcoderen.agent p");
  await refreshSession(SESSION);
  assert.equal(body()!.querySelector(".dcoderen.agent p"), kept, "the reply's markup was set again");
  answers.open_session = [prompt, { ...answered, steps: [{ kind: "text", html: "<p>Changed.</p>" }] }];
  await refreshSession(SESSION);
  assert.equal(body()!.querySelector(".dcoderen.agent p")?.textContent, "Changed.");
  const turn = turnsOf(body()!)[0];
  startRun(SESSION, turn, null);
  const events = follow(SESSION, turn);
  events.onmessage({ kind: "text", segment: 0, html: "<p>Local change</p>" });
  events.onmessage({ kind: "finished", status: "completed" });
  await refreshSession(SESSION);
  assert.equal(body()!.querySelector(".dcoderen.agent p")?.textContent, "Changed.");
});


test("a prompt with a fenced block shows as code, and copies as typed", async () => {
  for (const cmd of ["session_agents", "session_files", "session_sources", "list_questions"]) answers[cmd] = [];
  S.view = "chat";
  S.session = SESSION;
  bar.innerHTML = '<div class="dbody" id="body"></div><div class="dhints"></div>';
  const text = "Why does this fail?\n```rust\nfn main() {}\n```";
  const html = '<p>Why does this fail?</p>\n<pre><code class="language-rust">fn main() {}\n</code></pre>\n';
  answers.open_session = [{ ...prompt, text, html }];
  await refreshSession(SESSION);
  const said = body()!.querySelector(".dcoderen.user.md > .said");
  assert.equal(said?.querySelector("pre > code.language-rust")?.textContent, "fn main() {}\n");
  assert.ok(!said?.textContent?.includes("```"), "the fence shows as typed");
  assert.equal(askText(turnsOf(body()!)[0]), text);

  // A prompt just sent shows as typed, then as the desktop draws it.
  answers.prompt_markup = html;
  const turn = newTurn(text);
  assert.equal(el(turn).querySelector(".said")?.innerHTML, "Why does this fail?<br>```rust<br>fn main() {}<br>```");
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(el(turn).querySelector(".said pre > code")?.textContent, "fn main() {}\n");
  assert.equal(askText(turn), text);
  delete answers.prompt_markup;
});

test("a live transcription creates its prompt before existing work", () => {
  S.view = "chat";
  S.session = SESSION;
  bar.innerHTML = '<div class="dbody" id="body"></div><div class="dhints"></div>';
  const turn = newTurn("");
  startRun(SESSION, turn, null);
  heard(turn, "Spoken prompt");
  assert.equal(askText(turn), "Spoken prompt");
  const prompt = el(turn).querySelector(".dcoderen.user");
  assert.equal(prompt?.textContent, "YouSpoken prompt");
  assert.ok(prompt && el(turn).querySelector(".tools") && !!(prompt.compareDocumentPosition(el(turn).querySelector(".tools")!) & Node.DOCUMENT_POSITION_FOLLOWING));
});

test("retry drops the stopped turn and later turns after a history refresh", async () => {
  for (const cmd of ["session_agents", "session_files", "session_sources", "list_questions"]) answers[cmd] = [];
  S.view = "chat";
  S.session = SESSION;
  bar.innerHTML = '<div class="dbody" id="body"></div><div class="dhints"></div>';

  const turn = newTurn(PROMPT);
  turnState(turn).user = true;
  startRun(SESSION, turn, "run-1");
  stop();
  const stopped: HistoryTurn = { role: "assistant", at: 2, steps: [], replies: [], model: "", cut_short: true, stopped: "stopped" };
  const followUp: HistoryTurn = { ...prompt, text: "Later prompt", html: "<p>Later prompt</p>", at: 3 };
  answers.open_session = [prompt, stopped, followUp];
  await refreshSession(SESSION);
  assert.equal(turnsOf(body()!).length, 2);

  calls.length = 0;
  answers.rerun_prompt = new Promise(() => {});
  const retry = el(turn).querySelector<HTMLButtonElement>('button[data-act="retry"]');
  assert.ok(retry, "stopped turn shows Retry");
  retry.click();
  await new Promise(resolve => setImmediate(resolve));

  const turns = turnsOf(body()!);
  assert.equal(turns.length, 1, "the stopped turn and later turns were dropped");
  assert.equal(askText(turns[0]), PROMPT);
  assert.equal(body()!.querySelector(".dstopped"), null, "no old stopped row stays on screen");
  const rerunCall = calls.find(call => call.cmd === "rerun_prompt");
  assert.equal((rerunCall?.args as { at?: number; text?: string })?.at, 1);
  assert.equal((rerunCall?.args as { at?: number; text?: string })?.text, PROMPT);
  stop();
  delete answers.rerun_prompt;
});

// A live turn left in the page would keep its clock ticking.
test.after(() => { bar.innerHTML = ""; });
