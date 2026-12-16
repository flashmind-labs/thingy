import test from "node:test";
import assert from "node:assert/strict";
import { afterPick, isPicked, languageOptions, speakingLabel, speakingNote, toggled, type LanguageOption, type SpeakingLanguages } from "../src/settings/speaking-state.ts";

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

const automatic: LanguageOption = { kind: "automatic" };
const language = (code: string): LanguageOption => ({ kind: "language", choice: choices.find(c => c.code === code) ?? { code, name: code } });

test("the dropdown lists Automatic first, then the languages a search names", () => {
  const names = (options: LanguageOption[]) => options.map(o => o.kind === "automatic" ? "Automatic" : o.choice.name);
  assert.deepEqual(names(languageOptions(setting([], []), "")), ["Automatic", "English", "Spanish", "Dutch"]);
  assert.deepEqual(names(languageOptions(setting([], []), " SPA")), ["Spanish"]);
  assert.deepEqual(names(languageOptions(setting([], []), "auto")), ["Automatic"]);
  assert.deepEqual(names(languageOptions(setting([], []), "xyz")), []);
});

test("Automatic clears the picked languages, a language clears Automatic, none left is Automatic", () => {
  assert.equal(isPicked([], automatic), true);
  assert.equal(isPicked(["eng"], automatic), false);
  assert.equal(isPicked(["eng"], language("eng")), true);
  assert.deepEqual(afterPick([], language("eng")), ["eng"]);
  assert.deepEqual(afterPick(["eng"], language("spa")), ["eng", "spa"]);
  assert.deepEqual(afterPick(["eng", "spa"], automatic), []);
  assert.deepEqual(afterPick(["eng"], language("eng")), []);
});

test("the dropdown shows Automatic or the picked names", () => {
  assert.equal(speakingLabel(setting([], ["spa"])), "Automatic");
  assert.equal(speakingLabel(setting(["eng"], [])), "English");
  assert.equal(speakingLabel(setting(["eng", "spa"], [])), "English, Spanish");
});
