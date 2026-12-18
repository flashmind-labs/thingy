import { test } from "node:test";
import assert from "node:assert/strict";
import { chipPlace, isQuoteKey, quoteBlock, withQuote } from "../src/chat/quote-state.ts";

test("each line of a selection becomes a quote line", () => {
  assert.equal(quoteBlock("one\r\ntwo  \n\nthree"), "> one\n> two\n>\n> three");
  assert.equal(quoteBlock("\n\n  word\n \n"), ">   word");
  assert.equal(quoteBlock(" \n\t\n"), null);
});

test("a quote starts an empty prompt and the caret follows it", () => {
  assert.deepEqual(withQuote("", "> a"), { value: "> a\n\n", caret: 5 });
});

test("quotes go after the draft on a new paragraph and stack", () => {
  const first = withQuote("Look at this\n", "> a");
  assert.equal(first.value, "Look at this\n\n> a\n\n");
  const second = withQuote(first.value, "> b");
  assert.equal(second.value, "Look at this\n\n> a\n\n> b\n\n");
  assert.equal(second.caret, second.value.length);
});

test("only a plain Q outside composition quotes", () => {
  const plain = { key: "q", altKey: false, ctrlKey: false, metaKey: false, shiftKey: false, isComposing: false };
  assert.equal(isQuoteKey(plain), true);
  assert.equal(isQuoteKey({ ...plain, key: "Q" }), true);
  assert.equal(isQuoteKey({ ...plain, metaKey: true }), false);
  assert.equal(isQuoteKey({ ...plain, ctrlKey: true }), false);
  assert.equal(isQuoteKey({ ...plain, altKey: true }), false);
  assert.equal(isQuoteKey({ ...plain, shiftKey: true }), false);
  assert.equal(isQuoteKey({ ...plain, isComposing: true }), false);
  assert.equal(isQuoteKey({ ...plain, key: "c" }), false);
});

const bounds = { left: 0, top: 40, right: 400, bottom: 300 }, chip = { width: 80, height: 24 };

test("the chip sits under the selection's end", () => {
  assert.deepEqual(chipPlace({ left: 100, top: 100, right: 200, bottom: 118 }, chip, bounds), { left: 160, top: 124 });
});

test("the chip goes above the end when there is no room under", () => {
  assert.deepEqual(chipPlace({ left: 100, top: 270, right: 200, bottom: 288 }, chip, bounds), { left: 160, top: 240 });
});

test("the chip stays inside the messages, never over the top of the window", () => {
  assert.deepEqual(chipPlace({ left: 0, top: 0, right: 2, bottom: 290 }, chip, bounds), { left: 6, top: 270 });
  assert.deepEqual(chipPlace({ left: 380, top: 20, right: 398, bottom: 38 }, chip, bounds), { left: 314, top: 46 });
  assert.deepEqual(chipPlace({ left: 10, top: 45, right: 20, bottom: 295 }, chip, { left: 0, top: 40, right: 400, bottom: 60 }), { left: 6, top: 46 });
});
