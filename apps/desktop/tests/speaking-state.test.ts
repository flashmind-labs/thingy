import test from "node:test";
import assert from "node:assert/strict";
import { speakingNote, toggled, type SpeakingLanguages } from "../src/settings/speaking-state.ts";

const choices = [{ code: "eng", name: "English" }, { code: "spa", name: "Spanish" }, { code: "nld", name: "Dutch" }];
const setting = (languages: string[], automatic: string[]): SpeakingLanguages => ({ languages, automatic: automatic.map(code => choices.find(c => c.code === code) ?? { code, name: "Catalan" }), choices });

test("a tap adds a language at the end or takes it out", () => {
  assert.deepEqual(toggled([], "eng"), ["eng"]);
  assert.deepEqual(toggled(["eng"], "spa"), ["eng", "spa"]);
  assert.deepEqual(toggled(["eng", "spa"], "eng"), ["spa"]);
});

test("the note says what Thingy listens for", () => {
  assert.equal(speakingNote(setting([], [])), "Automatic, from what Thingy knows about you");
  assert.equal(speakingNote(setting([], ["spa", "eng", "cat"])), "Automatic: Spanish, English and Catalan, from what Thingy knows about you");
  assert.equal(speakingNote(setting(["eng"], ["spa"])), "Thingy hears only English and replies in it");
  assert.equal(speakingNote(setting(["eng", "spa", "nld"], [])), "Thingy listens only for English, Spanish and Dutch, and replies in them");
});
