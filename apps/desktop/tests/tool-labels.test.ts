import test from "node:test";
import assert from "node:assert/strict";
import { DESCRIBED, doneLabel, toolLabel } from "../src/chat/tools.ts";

test("connecting an app shows the server's words and reads as done after", () => {
  assert.ok(DESCRIBED.has("connect_app"));
  assert.equal(toolLabel("connect_app"), "Connecting an app");
  assert.equal(doneLabel("Connecting Fastmail…"), "Connected Fastmail");
  assert.equal(doneLabel("Adding a Fastmail account…"), "Added a Fastmail account");
});
