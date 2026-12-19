import test from "node:test";
import assert from "node:assert/strict";
import { answerArgs, answered, answeredChoice, answerLine, ASKING, failed, numberKey, press, ticked, typed, type ChoiceAsk } from "../src/chat/choice-cards-state.ts";

const ask: ChoiceAsk = {
  run_id: "run-1",
  query_id: "q-1",
  question: "Which account?",
  options: [{ label: "Work", description: "Office mail" }, { label: "Personal", description: "" }, { label: "Both", description: "" }],
  multi_select: false,
};
const several: ChoiceAsk = { ...ask, multi_select: true };

test("number keys pick the options the card has, and nothing else", () => {
  assert.equal(numberKey("1", ask), 0);
  assert.equal(numberKey("3", ask), 2);
  assert.equal(numberKey("4", ask), null);
  assert.equal(numberKey("0", ask), null);
  assert.equal(numberKey("7", ask), null);
  assert.equal(numberKey("a", ask), null);
  assert.equal(numberKey("12", ask), null);
});

test("a card that takes one sends the option pressed", () => {
  assert.deepEqual(press(ask, ASKING, 1), { phase: ASKING, send: { kind: "picked", options: [1] } });
  assert.deepEqual(press(ask, ASKING, 5).send, null);
  assert.deepEqual(press(ask, { kind: "sending", reply: { kind: "picked", options: [0] } }, 1).send, null);
});

test("a card that takes several ticks and unticks, then sends them in order", () => {
  let phase = press(several, ASKING, 2).phase;
  phase = press(several, phase, 0).phase;
  assert.deepEqual(phase, { kind: "asking", selected: [0, 2], error: null });
  assert.deepEqual(ticked(phase), { kind: "picked", options: [0, 2] });
  phase = press(several, phase, 2).phase;
  assert.deepEqual(ticked(phase), { kind: "picked", options: [0] });
  assert.equal(ticked(press(several, phase, 0).phase), null);
  assert.equal(press(several, phase, 1).send, null);
});

test("the answer goes as options or as the user's own words", () => {
  assert.deepEqual(answerArgs(ask, { kind: "picked", options: [1] }), { runId: "run-1", queryId: "q-1", picked: [1], typed: null });
  assert.deepEqual(answerArgs(ask, { kind: "typed", text: "the shared one" }), { runId: "run-1", queryId: "q-1", picked: null, typed: "the shared one" });
  assert.deepEqual(typed("  the shared one "), { kind: "typed", text: "the shared one" });
  assert.equal(typed("   "), null);
});

test("an answered card says what was picked or typed; a refused one is usable again", () => {
  const picked = answeredChoice(several, { kind: "picked", options: [0, 2] });
  assert.deepEqual(picked.picked, ["Work", "Both"]);
  assert.equal(answerLine(picked), "You picked: Work, Both");
  const own = answeredChoice(ask, { kind: "typed", text: "neither" });
  assert.equal(own.typed, "neither");
  assert.equal(answerLine(own), "You answered: neither");

  assert.deepEqual(answered({ kind: "picked", options: [0] }, true), { kind: "answered", reply: { kind: "picked", options: [0] } });
  assert.deepEqual(answered({ kind: "picked", options: [0] }, false), { kind: "gone" });
  assert.deepEqual(failed("offline"), { kind: "asking", selected: [], error: "It did not go through: offline" });
});
