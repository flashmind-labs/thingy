import test from "node:test";
import assert from "node:assert/strict";
import { previewOf, swipeCloses } from "../src/chat/panel-state.ts";

const file = (name: string, mime = "", size = 100) => ({ name, mime, size });

test("the panel shows PDFs and text, by type or else by name", () => {
  assert.equal(previewOf(file("invoice", "application/pdf")), "pdf");
  assert.equal(previewOf(file("invoice.PDF", "application/octet-stream")), "pdf");
  assert.equal(previewOf(file("notes.md", "text/markdown; charset=utf-8")), "text");
  assert.equal(previewOf(file("data.json", "application/json")), "text");
  assert.equal(previewOf(file("table.csv")), "text");
});

test("other files, web pages and very long text open in their own app", () => {
  assert.equal(previewOf(file("letter.docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document")), null);
  assert.equal(previewOf(file("page.html", "text/html")), null);
  assert.equal(previewOf(file("page.html")), null);
  assert.equal(previewOf(file("voice.txt", "audio/mpeg")), null);
  assert.equal(previewOf(file("huge.log", "text/plain", 50 * 1024 * 1024)), null);
  assert.equal(previewOf(file("noextension")), null);
});

test("a swipe closes the panel past a fifth of its width, or 88 pixels", () => {
  assert.equal(swipeCloses(60, 390), false);
  assert.equal(swipeCloses(90, 390), true);
  assert.equal(swipeCloses(90, 1200), true);
});
