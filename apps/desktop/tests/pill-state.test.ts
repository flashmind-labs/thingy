import test from "node:test";
import assert from "node:assert/strict";
import { compact, compactLabel, panelLines, readPanelView, toastMs, type PanelView } from "../src/avatar/pill-state.ts";

const view = (over: Partial<PanelView>): PanelView => ({
  phase: "listening", words: "", partial: "", line: null, step: null, speaking: false, hold_only: false, finishing: false, title: null, ...over,
});

test("before anything is said the user's line says what to do", () => {
  assert.deepEqual(panelLines(view({}), ""), { mode: "listen", you: { kind: "hint", text: "Start talking…" }, thingy: { kind: "none" } });
  assert.deepEqual(panelLines(view({ hold_only: true }), "").you, { kind: "hint", text: "Hold Option to talk" });
  assert.equal(panelLines(view({ hold_only: true }), "").mode, "idle");
  assert.equal(panelLines(view({ phase: "holding", hold_only: true }), "").mode, "hold");
});

test("words still being heard show after the settled ones, apart", () => {
  assert.deepEqual(panelLines(view({ phase: "holding", partial: "what is" }), "").you, { kind: "hearing", words: "", partial: "what is" });
  assert.deepEqual(panelLines(view({ phase: "holding", words: "What is", partial: " the weather" }), "").you, { kind: "hearing", words: "What is", partial: " the weather" });
  assert.deepEqual(panelLines(view({ words: "What is the  weather?" }), "").you, { kind: "hearing", words: "What is the weather?", partial: "" });
});

test("once Option comes up with nothing heard yet, the user's line says it is sending", () => {
  assert.deepEqual(panelLines(view({ phase: "holding", finishing: true }), "earlier").you, { kind: "hint", text: "Sending…" });
  assert.deepEqual(panelLines(view({ phase: "holding", words: "open notes", finishing: true }), "").you, { kind: "hearing", words: "open notes", partial: "" });
});

test("once sent, the last thing said stays until the user talks again", () => {
  const sent = "What is on my calendar today?";
  assert.deepEqual(panelLines(view({ phase: "thinking" }), sent), { mode: "think", you: { kind: "said", text: sent }, thingy: { kind: "thinking" } });
  assert.deepEqual(panelLines(view({ line: "Two meetings." }), sent).you, { kind: "said", text: sent });
  assert.deepEqual(panelLines(view({ words: "and tomorrow" }), sent).you, { kind: "hearing", words: "and tomorrow", partial: "" });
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

test("a long line keeps its newest words", () => {
  const long = panelLines(view({ phase: "thinking", line: `${"word ".repeat(60)}end.` }), "").thingy;
  assert.ok(long.kind === "reply" && long.text.length <= 140 && long.text.startsWith("…") && long.text.endsWith("end."));
  const heard = panelLines(view({ phase: "holding", words: "word ".repeat(60), partial: " still" }), "").you;
  assert.ok(heard.kind === "hearing" && heard.partial === " still" && heard.words.startsWith("…") && heard.words.length + heard.partial.length <= 140);
});

test("a voice note has no user line", () => {
  assert.deepEqual(panelLines(view({ phase: "speaking", line: "Hi from Anna", title: "Anna" }), "").you, { kind: "none" });
});

test("a view comes from the native event and anything else is dropped", () => {
  const read = readPanelView({ kind: "view", phase: "holding", words: "Hi", partial: " there", line: null, prev: null, step: null, speaking: false, hold_only: true, finishing: false, title: null, sheet: false });
  assert.deepEqual(read, view({ phase: "holding", words: "Hi", partial: " there", hold_only: true }));
  assert.equal(readPanelView({ phase: "listening", words: "" })?.partial, "");
  assert.equal(readPanelView({ phase: "dancing", words: "" }), null);
  assert.equal(readPanelView(null), null);
});

test("the pill stays small until something is said, heard back or toasted", () => {
  assert.equal(compact(panelLines(view({}), ""), null), true);
  assert.equal(compact(panelLines(view({}), ""), "Not sent"), false);
  assert.equal(compact(panelLines(view({ words: "open mail" }), ""), null), false);
  assert.equal(compact(panelLines(view({ phase: "thinking" }), ""), null), false);
  assert.equal(compact(panelLines(view({}), "open mail"), null), false);
});

test("a failure stays up long enough to read", () => {
  assert.ok(toastMs(true) >= 5000);
  assert.ok(toastMs(false) < toastMs(true));
});

test("the small pill says it listens, or how to talk", () => {
  assert.equal(compactLabel(panelLines(view({}), "")), "Listening");
  assert.equal(compactLabel(panelLines(view({ hold_only: true }), "")), "Hold Option to talk");
  assert.equal(compactLabel(panelLines(view({ finishing: true }), "")), "Sending…");
});
