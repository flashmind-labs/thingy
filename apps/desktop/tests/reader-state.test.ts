import test from "node:test";
import assert from "node:assert/strict";
import { FRAME_SANDBOX, frameCsp, frameDocument, offersImages, openableLink, readerDate, readFailure, shownHtml, type EmailBody, type EmailView } from "../src/chat/reader-state.ts";

const html: EmailBody = { kind: "html", blocked: "<p>no pictures</p>", shown: '<p><img src="https://example.com/a.png"></p>', remote_images: true };
const email = (body: EmailBody): EmailView => ({ subject: "Hi", from: "a@example.com", to: "", cc: "", date: null, body, attachments: [] });

test("the frame runs no scripts, submits no forms and moves no page", () => {
  const allowed = FRAME_SANDBOX.split(/\s+/).filter(Boolean);
  assert.deepEqual(allowed, ["allow-same-origin"]);
  for (const never of ["allow-scripts", "allow-forms", "allow-top-navigation", "allow-popups", "allow-modals"]) assert.ok(!allowed.includes(never), never);
});

test("remote pictures load only once the user asks", () => {
  assert.match(frameCsp(false), /img-src data:;/);
  assert.doesNotMatch(frameCsp(false), /https:/);
  assert.match(frameCsp(true), /img-src data: https: http:;/);
  for (const images of [false, true]) {
    assert.match(frameCsp(images), /default-src 'none'/);
    assert.match(frameCsp(images), /form-action 'none'/);
    assert.doesNotMatch(frameCsp(images), /script-src/);
  }
  assert.equal(shownHtml(html, false), "<p>no pictures</p>");
  assert.match(shownHtml(html, true) ?? "", /https:\/\/example.com\/a.png/);
  assert.equal(shownHtml({ kind: "text", text: "hi" }, false), null);
});

test("the frame's policy comes before the email", () => {
  const doc = frameDocument("<p>body</p>", false);
  assert.ok(doc.indexOf("Content-Security-Policy") < doc.indexOf("<p>body</p>"));
  assert.match(doc, /<meta name="referrer" content="no-referrer">/);
  assert.match(doc, /<body><p>body<\/p><\/body>/);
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
