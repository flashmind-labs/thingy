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

test("a block that grows keeps its elements", () => {
  const { document } = new JSDOM("<div></div>").window;
  const reply = document.querySelector("div")!;
  patchHtml(reply, "<ul><li>one</li></ul>");
  const list = reply.querySelector("ul"), item = reply.querySelector("li");

  patchHtml(reply, "<ul><li>one <b>two</b></li><li>three</li></ul><p>end</p>");
  assert.equal(reply.innerHTML, "<ul><li>one <b>two</b></li><li>three</li></ul><p>end</p>");
  assert.equal(reply.querySelector("ul"), list);
  assert.equal(reply.querySelector("li"), item);
});

test("a reply shows up to a limit, in whole words, with media and code whole", () => {
  const { document } = new JSDOM("<div></div>").window;
  const reply = document.querySelector("div")!;
  const html = "<p>Hello <b>wide world</b> again</p><pre><code>let a = 1;</code></pre><p>After</p>";

  patchHtml(reply, html, 8);
  assert.equal(reply.innerHTML, "<p>Hello <b>wide</b></p>");

  patchHtml(reply, html, "Hello wide world again".length);
  assert.equal(reply.innerHTML, "<p>Hello <b>wide world</b> again</p><pre><code>let a = 1;</code></pre>");

  patchHtml(reply, html);
  assert.equal(reply.innerHTML, html);
});
