import test from "node:test";
import assert from "node:assert/strict";
import { bubble, hears, panelLines, readPanelView, toastMs, type PanelView } from "../src/avatar/pill-state.ts";

const view = (over: Partial<PanelView>): PanelView => ({
  phase: "listening", words: "", partial: "", line: null, step: null, speaking: false, hold_only: false, finishing: false, title: null, ...over,
});

test("before anything is said the user's line says what to do", () => {
  assert.deepEqual(panelLines(view({}), ""), { mode: "listen", you: { kind: "hint", text: "Listening" }, thingy: { kind: "none" } });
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
  const long = panelLines(view({ phase: "thinking", line: `${"word ".repeat(100)}end.` }), "").thingy;
  assert.ok(long.kind === "reply" && long.text.length <= 400 && long.text.startsWith("…") && long.text.endsWith("end."));
  const heard = panelLines(view({ phase: "holding", words: "word ".repeat(100), partial: " still" }), "").you;
  assert.ok(heard.kind === "hearing" && heard.partial === " still" && heard.words.startsWith("…") && heard.words.length + heard.partial.length <= 400);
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

test("a failure stays up long enough to read", () => {
  assert.ok(toastMs(true) >= 5000);
  assert.ok(toastMs(false) < toastMs(true));
});

test("the pill's one line follows the dialogue: the user's words as they talk, then Thingy's reply in their place", () => {
  const line = (over: Partial<PanelView>, said = "") => bubble(panelLines(view(over), said), null);
  assert.deepEqual(line({}), { kind: "hint", text: "Listening" });
  assert.deepEqual(line({ hold_only: true }), { kind: "hint", text: "Hold Option to talk" });
  // Hands-free, the words still being heard show greyed after the settled ones.
  assert.deepEqual(line({ words: "What's on", partial: " my calendar" }), { kind: "hearing", words: "What's on", partial: " my calendar" });
  const sent = "What's on my calendar today?";
  assert.deepEqual(line({ phase: "thinking" }, sent), { kind: "said", text: sent, working: true });
  assert.deepEqual(line({ phase: "thinking", step: "Reading Calendar" }, sent), { kind: "step", text: "Reading Calendar" });
  assert.deepEqual(line({ phase: "speaking", line: "Two meetings.", speaking: true }, sent), { kind: "reply", text: "Two meetings.", streaming: true });
  // Done, the reply stays until the user talks again, and their words take its place.
  assert.deepEqual(line({ line: "Two meetings." }, sent), { kind: "reply", text: "Two meetings.", streaming: false });
  assert.deepEqual(line({ line: "Two meetings.", partial: "and tomorrow" }, sent), { kind: "hearing", words: "", partial: "and tomorrow" });
  assert.deepEqual(line({ phase: "waiting" }, sent), { kind: "waiting" });
  // At work on the Mac, the pill says what for: the strip at the top of the screen stays hidden behind it.
  assert.deepEqual(bubble(panelLines(view({ phase: "thinking" }), sent), null, "Open Safari"), { kind: "step", text: "Open Safari" });
});

test("a toast stands in for Thingy's line, but not over the user talking", () => {
  const failed = { text: "Out of model credits.", bad: true };
  assert.deepEqual(bubble(panelLines(view({ line: "Two meetings." }), ""), failed), { kind: "toast", text: "Out of model credits.", bad: true });
  assert.equal(bubble(panelLines(view({ words: "hello" }), ""), failed).kind, "hearing");
});

test("a long reply keeps its end, and long words keep the newest", () => {
  const reply = bubble(panelLines(view({ phase: "speaking", line: `${"word ".repeat(120)}the end.` }), ""), null);
  assert.ok(reply.kind === "reply" && reply.text.endsWith("the end.") && reply.text.startsWith("…"));
});

test("live mode hears all the time it is on, while Thingy works and speaks too", () => {
  assert.equal(hears(view({})), true);
  assert.equal(hears(view({ phase: "thinking", step: "Opening Safari" })), true);
  assert.equal(hears(view({ phase: "speaking", speaking: true })), true);
  assert.equal(hears(view({ hold_only: true })), false);
  assert.equal(hears(view({ phase: "holding", hold_only: true })), true);
  assert.equal(hears(view({ phase: "speaking", title: "A note" })), false);
});
