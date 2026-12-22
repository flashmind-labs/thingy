import { test } from "node:test";
import assert from "node:assert/strict";
import { quoteBlock, withQuote } from "../src/chat/quote-state.ts";

test("each line of a selection becomes a quote line", () => {
  assert.equal(quoteBlock("one\r\ntwo  \n\nthree"), "> one\n> two\n>\n> three");
  assert.equal(quoteBlock("\n\n  word\n \n"), ">   word");
  assert.equal(quoteBlock(" \n\t\n"), null);
});

test("quotes go after the draft on a new paragraph and stack", () => {
  const first = withQuote("Look at this\n", "> a");
  assert.equal(first.value, "Look at this\n\n> a\n\n");
  const second = withQuote(first.value, "> b");
  assert.equal(second.value, "Look at this\n\n> a\n\n> b\n\n");
  assert.equal(second.caret, second.value.length);
});
