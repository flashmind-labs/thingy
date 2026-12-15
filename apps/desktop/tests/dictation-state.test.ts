import test from "node:test";
import assert from "node:assert/strict";
import { IDLE, active, micLabel, parseEvent, promptText, started, step, stopping, type Dictation, type DictationEvent } from "../src/chat/dictation-state.ts";

const run = (state: Dictation, ...events: DictationEvent[]) => events.reduce(step, state);

test("partial words show after the settled ones and are replaced as they change", () => {
  const state = run(started(""), { kind: "listening" }, { kind: "partial", text: "hel" }, { kind: "partial", text: "hello" });
  assert.equal(state.phase, "listening");
  assert.equal(promptText(state.heard), "hello");
  const settled = run(state, { kind: "words", text: "Hello there." }, { kind: "partial", text: " how" });
  assert.ok(settled.phase !== "idle");
  assert.equal(promptText(settled.heard), "Hello there. how");
  const next = run(settled, { kind: "words", text: " How are you?" });
  assert.ok(next.phase !== "idle");
  assert.equal(promptText(next.heard), "Hello there. How are you?");
});

test("words go after what was typed, with one space between", () => {
  const typed = run(started("Note:"), { kind: "listening" }, { kind: "words", text: "buy milk" });
  assert.ok(typed.phase !== "idle");
  assert.equal(promptText(typed.heard), "Note: buy milk");
  const spaced = run(started("Note: "), { kind: "words", text: "buy milk" });
  assert.ok(spaced.phase !== "idle");
  assert.equal(promptText(spaced.heard), "Note: buy milk");
  // Nothing heard leaves the prompt as it was.
  const quiet = run(started("Note:"), { kind: "partial", text: "  " });
  assert.ok(quiet.phase !== "idle");
  assert.equal(promptText(quiet.heard), "Note:");
});

test("stopping waits for the last words, then the dictation ends", () => {
  const listening = run(started(""), { kind: "listening" }, { kind: "level", level: 3 });
  assert.deepEqual(listening.phase === "listening" && listening.level, 1);
  const stopped = stopping(listening);
  assert.equal(stopped.phase, "stopping");
  assert.equal(micLabel(stopped), "Finishing the last words");
  assert.ok(active(stopped));
  // Levels after the stop are not shown.
  assert.equal(step(stopped, { kind: "level", level: 0.5 }).phase, "stopping");
  assert.deepEqual(step(stopped, { kind: "done" }), IDLE);
  assert.equal(stopping(IDLE), IDLE);
});

test("a failure ends the dictation with its message", () => {
  const failed = run(started(""), { kind: "failed", message: "Voice is not set up on your assistant yet." });
  assert.deepEqual(failed, { phase: "idle", error: "Voice is not set up on your assistant yet." });
  assert.equal(micLabel(failed), "Dictate");
  // Nothing more happens to an ended dictation.
  assert.equal(step(failed, { kind: "words", text: "late" }), failed);
});

test("only well formed native events are taken", () => {
  assert.deepEqual(parseEvent({ kind: "partial", text: "hi" }), { kind: "partial", text: "hi" });
  assert.deepEqual(parseEvent({ kind: "level", level: 0.2 }), { kind: "level", level: 0.2 });
  assert.deepEqual(parseEvent({ kind: "failed", message: "no" }), { kind: "failed", message: "no" });
  assert.equal(parseEvent({ kind: "words" }), null);
  assert.equal(parseEvent({ kind: "level", level: "loud" }), null);
  assert.equal(parseEvent({ kind: "other" }), null);
  assert.equal(parseEvent("words"), null);
  assert.equal(parseEvent(null), null);
});
