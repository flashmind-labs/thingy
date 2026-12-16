import test from "node:test";
import assert from "node:assert/strict";
import { DESCRIBED, doneLabel, stepLabel, toolLabel } from "../src/chat/tools.ts";

test("connecting an app shows the server's words and reads as done after", () => {
  assert.ok(DESCRIBED.has("connect_app"));
  assert.equal(toolLabel("connect_app"), "Connecting an app");
  assert.equal(doneLabel("Connecting Fastmail…"), "Connected Fastmail");
  assert.equal(doneLabel("Adding a Fastmail account…"), "Added a Fastmail account");
});

test("an app step reads as its tool, with a batch's count, live and saved alike", () => {
  // Composio's own summary of the arguments stays out of the chat.
  assert.equal(stepLabel("OUTLOOK_MOVE_MESSAGE", "[composio:outlook] outlook_move_message message_id=\"m1\""), "Outlook: move message");
  assert.equal(stepLabel("OUTLOOK_BATCH_MOVE_MESSAGES", "20 items"), "Outlook: batch move messages, 20 items");
  assert.equal(stepLabel("connect_app", "Connecting Fastmail…"), "Connecting Fastmail…");
  assert.equal(stepLabel("", ""), "Using a tool");
});
