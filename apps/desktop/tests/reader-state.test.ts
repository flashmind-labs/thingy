import test from "node:test";
import assert from "node:assert/strict";
import { JSDOM } from "jsdom";
import { EMAIL_STYLE, emailContent, offersImages, openableLink, readerDate, readFailure, shownHtml, type EmailBody, type EmailView } from "../src/chat/reader-state.ts";

const html: EmailBody = { kind: "html", blocked: "<p>no pictures</p>", shown: '<p><img src="https://example.com/a.png"></p>', remote_images: true };
const email = (body: EmailBody): EmailView => ({ subject: "Hi", from: "a@example.com", to: "", cc: "", date: null, body, attachments: [] });

const { window } = new JSDOM("");
Object.assign(globalThis, { DOMParser: window.DOMParser, HTMLElement: window.HTMLElement });

test("an email's CSS leaves its markup for the CSSOM and nothing that runs or loads stays", () => {
  const content = emailContent([
    "<style>.big{font-size:20px}</style>",
    '<base href="https://evil.example/"><meta http-equiv="refresh" content="0;url=https://evil.example/"><link rel="stylesheet" href="https://evil.example/a.css">',
    '<p class="big" style="color:red" onclick="alert(1)">Hello <b>there</b></p><script>alert(2)</script><iframe src="https://evil.example/"></iframe>',
  ].join(""));
  assert.equal(content.css, ".big{font-size:20px}");
  assert.equal(content.inline.length, 1);
  assert.equal(content.inline[0]?.css, "color:red");
  const holder = window.document.createElement("div");
  holder.append(...content.nodes);
  assert.equal(holder.innerHTML, '<p class="big">Hello <b>there</b></p>');
});

test("remote pictures show only once the user asks", () => {
  assert.equal(shownHtml(html, false), "<p>no pictures</p>");
  assert.match(shownHtml(html, true) ?? "", /https:\/\/example.com\/a.png/);
  assert.equal(shownHtml({ kind: "text", text: "hi" }, false), null);
});

test("the reader's look keeps the app's styles out of the email", () => {
  assert.match(EMAIL_STYLE, /^:host\{all:initial;/);
  assert.match(EMAIL_STYLE, /background:#fff/);
});

test("Show images is offered only for HTML with remote pictures not yet shown", () => {
  assert.equal(offersImages({ kind: "ready", email: email(html), images: false }), true);
  assert.equal(offersImages({ kind: "ready", email: email(html), images: true }), false);
  assert.equal(offersImages({ kind: "ready", email: email({ ...html, remote_images: false }), images: false }), false);
  assert.equal(offersImages({ kind: "ready", email: email({ kind: "text", text: "hi" }), images: false }), false);
  assert.equal(offersImages({ kind: "loading" }), false);
});

test("only web links open from an email", () => {
  assert.equal(openableLink("https://example.com/a b"), "https://example.com/a%20b");
  assert.equal(openableLink("http://example.com"), "http://example.com/");
  for (const no of ["mailto:a@example.com", "javascript:alert(1)", "#top", "data:text/html,x", "", null]) assert.equal(openableLink(no), null, String(no));
});

test("dates read in the user's time and failures say what to expect", () => {
  assert.equal(readerDate(null), "");
  assert.equal(readerDate("not a date"), "");
  assert.notEqual(readerDate("2026-12-01T09:30:00Z", "en-GB"), "");
  assert.equal(readFailure("bad request: unknown op 441"), "This server cannot open emails yet.");
  assert.match(readFailure("conflict: Could not read this email"), /moved or deleted/);
});
