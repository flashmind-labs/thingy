import test from "node:test";
import assert from "node:assert/strict";
import { loadSceneFiles, sceneFileIds, type SceneFile } from "../src/chat/scene-files.ts";

const block = (...files: string[]) => JSON.stringify({ objects: files.map(file => ({ type: "model", file })) });
const settle = () => new Promise(done => setTimeout(done));

test("model files are found once each, inside groups too", () => {
  const source = JSON.stringify({ objects: [
    { type: "model", file: "a" }, { type: "box" },
    { type: "group", children: [{ type: " Model ", file: "b" }, { type: "group", children: [{ type: "model", file: "a" }] }] },
  ] });
  assert.deepEqual(sceneFileIds(source), ["a", "b"]);
});

test("other text, ids that are not text and other types name no file", () => {
  for (const source of ["", "{", "null", "[]", '{"objects":{}}', '{"objects":[null,3,{"type":"model","file":7},{"type":"model"},{"type":"box","file":"a"}]}']) {
    assert.deepEqual(sceneFileIds(source), [], source);
  }
});

test("a file two scenes show is read once, and again after both have gone", async () => {
  let reads = 0;
  const sent: SceneFile[] = [];
  const read = () => { reads++; return Promise.resolve(btoa("glTF")); };
  const first = loadSceneFiles(block("one"), read, file => sent.push(file));
  const second = loadSceneFiles(block("one"), read, file => sent.push(file));
  await settle();
  assert.equal(reads, 1);
  assert.deepEqual(sent.map(file => "bytes" in file && new TextDecoder().decode(file.bytes)), ["glTF", "glTF"]);

  first();
  first();
  const third = loadSceneFiles(block("one"), read, () => {});
  assert.equal(reads, 1);
  second();
  third();
  loadSceneFiles(block("one"), read, () => {})();
  assert.equal(reads, 2);
});

test("a failed read says why, and is tried again next time", async () => {
  const sent: SceneFile[] = [];
  const release = loadSceneFiles(block("bad"), () => Promise.reject("No longer available"), file => sent.push(file));
  await settle();
  const again = loadSceneFiles(block("bad"), () => Promise.reject(new Error("inner detail")), file => sent.push(file));
  await settle();
  const large = loadSceneFiles(block("bad"), () => Promise.reject("File unavailable or too large to preview"), file => sent.push(file));
  await settle();
  assert.deepEqual(sent.map(file => "error" in file && file.error), [
    "This model is no longer available.", "Could not load this model.", "This model is too large to show here. Open the chat on a computer.",
  ]);
  const phone = loadSceneFiles(block("bad"), () => Promise.reject("not found"), file => sent.push(file));
  await settle();
  assert.deepEqual(sent.at(-1), { id: "bad", error: "This model is no longer available." });
  large();
  phone();
  release();
  again();
});

test("a scene that has gone gets no file", async () => {
  const sent: SceneFile[] = [];
  loadSceneFiles(block("late"), () => Promise.resolve(""), file => sent.push(file))();
  await settle();
  assert.deepEqual(sent, []);
});
