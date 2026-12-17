import test from "node:test";
import assert from "node:assert/strict";
import { HEARD_NOTHING, IDLE, active, micLabel, noteClock, noteMessage, parseEvent, promptText, recordingNote, started, step, stopping, type Dictation, type DictationEvent } from "../src/chat/dictation-state.ts";

const run = (state: Dictation, ...events: DictationEvent[]) => events.reduce(step, state);

test("partial words show after the settled ones and are replaced as they change", () => {
  const state = run(started("", "dictate"), { kind: "listening" }, { kind: "partial", text: "hel" }, { kind: "partial", text: "hello" });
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
  const typed = run(started("Note:", "dictate"), { kind: "listening" }, { kind: "words", text: "buy milk" });
  assert.ok(typed.phase !== "idle");
  assert.equal(promptText(typed.heard), "Note: buy milk");
  const spaced = run(started("Note: ", "dictate"), { kind: "words", text: "buy milk" });
  assert.ok(spaced.phase !== "idle");
  assert.equal(promptText(spaced.heard), "Note: buy milk");
  // Nothing heard leaves the prompt as it was.
  const quiet = run(started("Note:", "dictate"), { kind: "partial", text: "  " });
  assert.ok(quiet.phase !== "idle");
  assert.equal(promptText(quiet.heard), "Note:");
});

test("stopping waits for the last words, then the dictation ends", () => {
  const listening = run(started("", "dictate"), { kind: "listening" }, { kind: "level", level: 3 });
  assert.deepEqual(listening.phase === "listening" && listening.level, 1);
  const stopped = stopping(listening);
  assert.equal(stopped.phase, "stopping");
  assert.equal(micLabel(stopped, "dictate"), "Finishing the last words");
  assert.ok(active(stopped));
  // Levels after the stop are not shown.
  assert.equal(step(stopped, { kind: "level", level: 0.5 }).phase, "stopping");
  assert.deepEqual(step(stopped, { kind: "done" }), IDLE);
  assert.equal(stopping(IDLE), IDLE);
});

test("a failure ends the dictation with its message", () => {
  const failed = run(started("", "dictate"), { kind: "failed", message: "Voice is not set up on your assistant yet." });
  assert.deepEqual(failed, { phase: "idle", error: "Voice is not set up on your assistant yet." });
  assert.equal(micLabel(failed, "dictate"), "Dictate");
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

test("a voice note sends the prompt with its words once its last words are in", () => {
  const note = run(started("Also:", "note"), { kind: "listening" }, { kind: "words", text: "call Sam" }, { kind: "partial", text: " at five" });
  assert.ok(recordingNote(note));
  const stopped = stopping(note);
  assert.equal(micLabel(stopped, "note"), "Sending the voice note");
  // Nothing goes out before the end.
  assert.equal(noteMessage(stopped, { kind: "words", text: " at five" }), null);
  const last = step(stopped, { kind: "words", text: " at five" });
  assert.equal(noteMessage(last, { kind: "done" }), "Also: call Sam at five");
  assert.deepEqual(step(last, { kind: "done" }), IDLE);
});

test("a voice note that heard nothing sends nothing and says so", () => {
  const quiet = run(started("draft", "note"), { kind: "listening" }, { kind: "partial", text: "  " });
  assert.equal(noteMessage(quiet, { kind: "done" }), null);
  assert.deepEqual(step(quiet, { kind: "done" }), { phase: "idle", error: HEARD_NOTHING });
});

test("dictation never sends, and a failed note keeps its words for the prompt", () => {
  const dictated = run(started("", "dictate"), { kind: "listening" }, { kind: "words", text: "hello" });
  assert.equal(recordingNote(dictated), false);
  assert.equal(noteMessage(dictated, { kind: "done" }), null);
  assert.deepEqual(step(dictated, { kind: "done" }), IDLE);
  const note = run(started("", "note"), { kind: "listening" }, { kind: "words", text: "hello" });
  assert.equal(noteMessage(note, { kind: "failed", message: "Dictation stopped." }), null);
});

test("the mic button names what a press does in the bar and in the window", () => {
  assert.equal(micLabel(IDLE, "note"), "Record a voice note");
  assert.equal(micLabel(IDLE, "dictate"), "Dictate");
  const listening = run(started("", "note"), { kind: "listening" });
  assert.equal(micLabel(listening, "note"), "Send the voice note");
});

test("the voice note's clock shows minutes and seconds", () => {
  assert.equal(noteClock(0), "0:00");
  assert.equal(noteClock(7_900), "0:07");
  assert.equal(noteClock(65_000), "1:05");
});
