import test from "node:test";
import assert from "node:assert/strict";
import { readLocalStatus, readLocalView, statusLine } from "../src/connect/local-state.ts";

test("what Rust answers is read as the server on this Mac or not at all", () => {
  assert.deepEqual(readLocalView({ available: true, mode: "this-mac", status: { state: "running" }, has_key: true }), { available: true, mode: "this-mac", status: { state: "running" }, hasKey: true });
  assert.deepEqual(readLocalView({ available: false, mode: "remote", status: { state: "missing" }, has_key: false })?.mode, "remote");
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
