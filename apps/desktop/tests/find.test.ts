import { test } from "node:test";
import assert from "node:assert/strict";
import { nextMatch, searchPattern, textMatches } from "../src/chat/find-state.ts";

test("find is literal and case insensitive", () => {
  assert.deepEqual(textMatches("A.b a.B axb", "a.b"), [{ start: 0, end: 3 }, { start: 4, end: 7 }]);
  assert.deepEqual(textMatches("[a] [a]", "[a]"), [{ start: 0, end: 3 }, { start: 4, end: 7 }]);
});

test("matches keep original Unicode offsets", () => {
  assert.deepEqual(textMatches("İ café CAFÉ 🐝", "café"), [{ start: 2, end: 6 }, { start: 7, end: 11 }]);
  assert.deepEqual(textMatches("İİ", "İ"), [{ start: 0, end: 1 }, { start: 1, end: 2 }]);
});

test("next and previous wrap at both ends", () => {
  assert.equal(nextMatch(2, 3, 1), 0);
  assert.equal(nextMatch(0, 3, -1), 2);
  assert.equal(nextMatch(0, 0, 1), -1);
  assert.equal(nextMatch(-1, 1, 1), 0);
});

test("regex errors are reported and the same input stays literal by default", () => {
  assert.throws(() => searchPattern("[", true), SyntaxError);
  assert.deepEqual(textMatches("[literal]", searchPattern("[")), [{ start: 0, end: 1 }]);
  assert.equal(searchPattern("", true), null);
});

test("zero length regex matches are skipped without losing later text matches", () => {
  assert.deepEqual(textMatches("word", searchPattern("^|$|(?=o)", true)), []);
  assert.deepEqual(textMatches("ab", searchPattern("a*", true)), [{ start: 0, end: 1 }]);
  assert.deepEqual(textMatches("🐝🐝", searchPattern("(?=.)", true)), []);
});
