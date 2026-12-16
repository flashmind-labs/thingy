import test from "node:test";
import assert from "node:assert/strict";
import { OPTIONAL_KEYS, optionalKeyRow, readLocalStatus, readLocalView, statusLine } from "../src/connect/local-state.ts";

test("what Rust answers is read as the server on this Mac or not at all", () => {
  assert.deepEqual(readLocalView({ available: true, mode: "this-mac", status: { state: "running" }, has_key: true, saved_keys: [] }), { available: true, mode: "this-mac", status: { state: "running" }, hasKey: true, savedKeys: [] });
  assert.deepEqual(readLocalView({ available: false, mode: "remote", status: { state: "missing" }, has_key: false, saved_keys: [] })?.mode, "remote");
  assert.equal(readLocalView({ available: true, mode: "remote", status: { state: "running" }, has_key: true }), null);
  assert.equal(readLocalView(null), null);
  assert.equal(readLocalView({ available: true, mode: "elsewhere", status: { state: "running" }, has_key: true }), null);
  assert.equal(readLocalView({ available: true, mode: "remote", status: { state: "napping" }, has_key: true }), null);
});

test("each status reads with its parts", () => {
  assert.deepEqual(readLocalStatus({ state: "starting", step: "server" }), { state: "starting", step: "server" });
  assert.equal(readLocalStatus({ state: "starting", step: "coffee" }), null);
  assert.deepEqual(readLocalStatus({ state: "failed", message: "no", log: ["a", 3, "b"] }), { state: "failed", message: "no", log: ["a", "b"] });
  assert.equal(readLocalStatus({ state: "failed", message: "no" }), null);
});

test("the status says in a few words what it is doing", () => {
  assert.deepEqual(statusLine({ state: "running" }), { dot: "ok", text: "Running on this Mac" });
  assert.deepEqual(statusLine({ state: "starting", step: "database" }), { dot: "busy", text: "Starting the database…" });
  assert.equal(statusLine({ state: "needs-key" }).dot, "bad");
  assert.equal(statusLine({ state: "failed", message: "x", log: [] }).text, "Not running");
});

test("the saved optional keys read by name, and unknown names are dropped", () => {
  const view = readLocalView({ available: true, mode: "this-mac", status: { state: "running" }, has_key: true, saved_keys: ["firecrawl", "openrouter", "composio", 7] });
  assert.deepEqual(view?.savedKeys, ["firecrawl", "composio"]);
});

test("each optional key says what it turns on", () => {
  assert.deepEqual(OPTIONAL_KEYS.map(info => info.key), ["composio", "firecrawl", "elevenlabs"]);
  assert.ok(OPTIONAL_KEYS.every(info => info.enables.length > 0 && info.label.endsWith("key")));
  assert.match(OPTIONAL_KEYS[0].enables, /Connected apps/);
  assert.match(OPTIONAL_KEYS[1].enables, /Web search/);
});

test("an optional key's row saves what is typed and removes a saved key", () => {
  assert.deepEqual(optionalKeyRow(false, ""), { placeholder: "Not set", canSave: false, canRemove: false });
  assert.deepEqual(optionalKeyRow(false, " fc-1 "), { placeholder: "Not set", canSave: true, canRemove: false });
  assert.deepEqual(optionalKeyRow(true, ""), { placeholder: "Saved in your Keychain", canSave: false, canRemove: true });
  assert.deepEqual(optionalKeyRow(true, "fc-2"), { placeholder: "Saved in your Keychain", canSave: true, canRemove: false });
});
