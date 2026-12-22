import test from "node:test";
import assert from "node:assert/strict";
import { afterPick, isPicked, type LanguageOption } from "../src/settings/speaking-state.ts";

const choices = [{ code: "eng", name: "English" }, { code: "spa", name: "Spanish" }, { code: "nld", name: "Dutch" }];

const automatic: LanguageOption = { kind: "automatic" };
const language = (code: string): LanguageOption => ({ kind: "language", choice: choices.find(c => c.code === code) ?? { code, name: code } });

test("Automatic clears the picked languages, a language clears Automatic, none left is Automatic", () => {
  assert.equal(isPicked([], automatic), true);
  assert.equal(isPicked(["eng"], automatic), false);
  assert.equal(isPicked(["eng"], language("eng")), true);
  assert.deepEqual(afterPick([], language("eng")), ["eng"]);
  assert.deepEqual(afterPick(["eng"], language("spa")), ["eng", "spa"]);
  assert.deepEqual(afterPick(["eng", "spa"], automatic), []);
  assert.deepEqual(afterPick(["eng"], language("eng")), []);
});
