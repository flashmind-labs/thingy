import test from "node:test";
import assert from "node:assert/strict";
import { extensionOf, playableAs, previewOf, swipeCloses } from "../src/chat/panel-state.ts";

const file = (name: string, mime = "", size = 100) => ({ name, mime, size });

test("the panel shows a file by its type, or by its name when the type says little", () => {
  const shown: [string, string, ReturnType<typeof previewOf>][] = [
    ["invoice", "application/pdf", "pdf"], ["invoice.PDF", "application/octet-stream", "pdf"],
    ["notes.md", "text/markdown; charset=utf-8", "markdown"], ["data.json", "application/json", "text"], ["main.rs", "", "text"],
    ["table.csv", "", "sheet"], ["table.csv", "application/vnd.ms-excel", "sheet"], ["export", "text/csv", "sheet"],
    ["budget.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "sheet"], ["old.xls", "application/vnd.ms-excel", "sheet"], ["plan.ods", "application/zip", "sheet"],
    ["page.html", "text/html", "page"], ["page.htm", "", "page"],
    ["chair.glb", "model/gltf-binary", "model"], ["chair.stl", "application/octet-stream", "model"], ["chair.obj", "text/plain", "model"], ["chair.gltf", "application/json", "model"],
  ];
  for (const [name, mime, preview] of shown) assert.equal(previewOf(file(name, mime)), preview, `${name} ${mime}`);
});

test("the reader of a file is picked by the same rule", () => {
  assert.equal(extensionOf(file("export", "text/csv")), "csv");
  assert.equal(extensionOf(file("table.csv", "application/vnd.ms-excel")), "csv");
  assert.equal(extensionOf(file("old", "application/vnd.ms-excel")), "xls");
  assert.equal(extensionOf(file("Chair.STL")), "stl");
});

test("other files and very long text open in their own app", () => {
  for (const [name, mime] of [["letter.docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"], ["voice.txt", "audio/mpeg"], ["noextension", ""], ["archive.zip", "application/zip"]]) assert.equal(previewOf(file(name, mime)), null, name);
  assert.equal(previewOf(file("huge.log", "text/plain", 50 * 1024 * 1024)), null);
  assert.equal(previewOf(file("huge.md", "text/markdown", 50 * 1024 * 1024)), null);
});

test("the chat plays sound and video in place", () => {
  assert.equal(playableAs(file("note.ogg", "audio/ogg")), "audio");
  assert.equal(playableAs(file("clip.MOV", "application/octet-stream")), "video");
  assert.equal(playableAs(file("song.mp3")), "audio");
  assert.equal(playableAs(file("song.mp3", "text/plain")), null);
  assert.equal(playableAs(file("report.pdf", "application/pdf")), null);
});

test("a swipe closes the panel past a fifth of its width, or 88 pixels", () => {
  assert.equal(swipeCloses(60, 390), false);
  assert.equal(swipeCloses(90, 390), true);
  assert.equal(swipeCloses(90, 1200), true);
});
