import assert from "node:assert/strict";
import { test } from "node:test";
import { JSDOM } from "jsdom";
import { patchHtml } from "../src/ui/patch-html.ts";

test("a longer reply keeps the blocks it already shows", () => {
  const { document } = new JSDOM("<div></div>").window;
  const reply = document.querySelector("div")!;
  patchHtml(reply, "<pre><code>a</code></pre><p>one</p>");
  const pre = reply.querySelector("pre")!;
  pre.before(document.createElement("iframe"));
  const frame = reply.querySelector("iframe");

  patchHtml(reply, "<pre><code>a</code></pre><p>one two</p>");
  assert.equal(reply.querySelector("pre"), pre);
  assert.equal(reply.querySelector("iframe"), frame);
  assert.equal(reply.querySelector("p")!.textContent, "one two");

  patchHtml(reply, "<p>other</p>");
  assert.equal(reply.innerHTML, "<p>other</p>");
});
