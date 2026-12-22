import test from "node:test";
import assert from "node:assert/strict";
import { stepLabel } from "../src/chat/tools.ts";

test("an app step reads as its tool, with a batch's count, live and saved alike", () => {
  // Composio's own summary of the arguments stays out of the chat.
  assert.equal(stepLabel("OUTLOOK_MOVE_MESSAGE", "[composio:outlook] outlook_move_message message_id=\"m1\""), "Outlook: move message");
  assert.equal(stepLabel("OUTLOOK_BATCH_MOVE_MESSAGES", "20 items"), "Outlook: batch move messages, 20 items");
  assert.equal(stepLabel("connect_app", "Connecting Fastmail…"), "Connecting Fastmail…");
  assert.equal(stepLabel("", ""), "Using a tool");
});
