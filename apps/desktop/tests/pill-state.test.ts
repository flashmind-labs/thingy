import test from "node:test";
import assert from "node:assert/strict";
import { hears, island, leadText, panelLines, readPanelView, type PanelView, type Row } from "../src/avatar/pill-state.ts";

const view = (over: Partial<PanelView>): PanelView => ({
  phase: "listening", words: "", partial: "", steady: "", ready: true, line: null, step: null, step_app: null, reply: "", rows: [], progress: null, sounds: true, speaking: false, hold_only: false, finishing: false, title: null, ...over,
});

test("the reply streams into Thingy's line as it is written, and stays once done", () => {
  assert.deepEqual(panelLines(view({ phase: "thinking", line: "You have" }), "x").thingy, { kind: "reply", text: "You have", streaming: true });
  assert.deepEqual(panelLines(view({ phase: "speaking", line: "You have two meetings.", speaking: true }), "x"), { mode: "speak", you: { kind: "said", text: "x" }, thingy: { kind: "reply", text: "You have two meetings.", streaming: true } });
  assert.deepEqual(panelLines(view({ line: "You have two meetings." }), "x").thingy, { kind: "reply", text: "You have two meetings.", streaming: false });
});

test("while Thingy acts its step shows as a status, and the reply's words take over", () => {
  assert.deepEqual(panelLines(view({ phase: "thinking", step: "Opening  Safari" }), "x").thingy, { kind: "step", text: "Opening Safari" });
  assert.deepEqual(panelLines(view({ phase: "thinking", line: "Looking", step: "Opening Safari" }), "x").thingy, { kind: "step", text: "Opening Safari" });
  // An early turn at work while the user still talks.
  assert.deepEqual(panelLines(view({ words: "and then", step: "Opening Safari" }), "x").thingy, { kind: "step", text: "Opening Safari" });
  assert.deepEqual(panelLines(view({ phase: "speaking", line: "Safari is open.", step: "Opening Safari" }), "x").thingy, { kind: "reply", text: "Safari is open.", streaming: true });
  assert.deepEqual(panelLines(view({ phase: "waiting" }), "x"), { mode: "wait", you: { kind: "said", text: "x" }, thingy: { kind: "waiting" } });
});

test("a view comes from the native event and anything else is dropped", () => {
  const read = readPanelView({ kind: "view", phase: "holding", words: "Hi", partial: " there", line: null, prev: null, step: null, speaking: false, hold_only: true, finishing: false, title: null, sheet: false });
  assert.deepEqual(read, view({ phase: "holding", words: "Hi", partial: " there", hold_only: true }));
  assert.equal(readPanelView({ phase: "listening", words: "" })?.partial, "");
  assert.equal(readPanelView({ phase: "dancing", words: "" }), null);
  assert.equal(readPanelView(null), null);
});

const row = (over: Partial<Row>): Row => ({
  kind: "event", title: "Design Review", subtitle: null, start: null, end: null, app: null, url: null, image: null, people: [], facts: [], ...over,
});

test("left of the notch the capsule says what goes on, and right of it the voice or the task's steps", () => {
  const top = (over: Partial<PanelView>, said = "", doing: string | null = null, gone: string | null = null) => island(panelLines(view(over), said), view(over), null, doing, gone);
  const bars = { kind: "bars", on: true };
  // Only listening: the robot with a lit dot, and the voice's bars.
  assert.deepEqual(top({}), { lead: { kind: "ready", on: true }, trail: bars, rows: [], reply: null });
  assert.deepEqual(top({ hold_only: true }).lead, { kind: "ready", on: false });
  // Until the microphone sends its first sound it says it is starting, with its bars flat.
  assert.deepEqual(top({ ready: false }), { lead: { kind: "starting" }, trail: { kind: "bars", on: false }, rows: [], reply: null });
  assert.equal(leadText({ kind: "starting" }), "Starting…");
  // Push to talk between holds is not starting: nothing listens yet anyway.
  assert.deepEqual(top({ ready: false, hold_only: true }).lead, { kind: "ready", on: false });
  // Words the guess kept as it grew read as settled; only the tail still changing is greyed.
  assert.deepEqual(top({ partial: "Open my GitHub notifica", steady: "Open my " }).lead, { kind: "hearing", words: "Open my", partial: " GitHub notifica" });
  assert.deepEqual(top({ words: "Hi.", partial: " open my mail", steady: " open my " }).lead, { kind: "hearing", words: "Hi. open my", partial: " mail" });
  assert.deepEqual(top({ partial: "Open my", steady: "Close " }).lead, { kind: "hearing", words: "", partial: "Open my" });
  // The words still being heard show greyed after the settled ones; a lone word still changing waits for more.
  assert.deepEqual(top({ words: "Open my GitHub", partial: " notifica" }).lead, { kind: "hearing", words: "Open my GitHub", partial: " notifica" });
  assert.deepEqual(top({ partial: "And" }).lead, { kind: "ready", on: true });
  assert.deepEqual(top({ words: "And" }).lead, { kind: "hearing", words: "And", partial: "" });
  const sent = "Open my GitHub notifications";
  assert.deepEqual(top({ phase: "thinking" }, sent).lead, { kind: "working", text: "Thinking", app: null });
  // At work on the Mac, it says what for: the strip at the top of the screen stays hidden behind it.
  assert.deepEqual(top({ phase: "thinking" }, sent, "Open Safari").lead, { kind: "working", text: "Open Safari", app: null });
  const step = top({ phase: "thinking", step: "Opening github.com", step_app: "github", progress: { done: 2, total: 3 } }, sent);
  assert.deepEqual(step.lead, { kind: "working", text: "Opening github.com", app: "github" });
  assert.deepEqual(step.trail, { kind: "progress", done: 2, total: 3 });
  assert.deepEqual(top({ phase: "thinking", step: "Opening github.com" }, sent).trail, bars);
  assert.deepEqual(top({ phase: "waiting" }, sent).lead, { kind: "waiting" });
  // Done: the reply on one line, and the rows it found, until it is dismissed.
  const rows = [row({})];
  const done = top({ line: "Done.", reply: "Opened, **62** notifications", rows }, sent);
  assert.deepEqual(done, { lead: { kind: "reply", text: "Opened, 62 notifications", streaming: false }, trail: bars, rows, reply: "Opened, 62 notifications|1" });
  assert.deepEqual(top({ line: "Done.", reply: "Opened, **62** notifications", rows }, sent, null, done.reply), { lead: { kind: "ready", on: true }, trail: bars, rows: [], reply: null });
  // Still written, the reply keeps every word so far.
  const words = `${"word ".repeat(40)}end.`;
  assert.deepEqual(top({ phase: "speaking", speaking: true, line: words }, sent).lead, { kind: "reply", text: words, streaming: true });
  // The user talking again takes the line back.
  assert.equal(top({ line: "Two meetings.", partial: "and tomorrow" }, sent).lead.kind, "hearing");
});

test("live mode hears all the time it is on, while Thingy works and speaks too", () => {
  assert.equal(hears(view({})), true);
  assert.equal(hears(view({ phase: "thinking", step: "Opening Safari" })), true);
  assert.equal(hears(view({ phase: "speaking", speaking: true })), true);
  assert.equal(hears(view({ hold_only: true })), false);
  assert.equal(hears(view({ phase: "holding", hold_only: true })), true);
  assert.equal(hears(view({ phase: "speaking", title: "A note" })), false);
});
