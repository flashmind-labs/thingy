import test from "node:test";
import assert from "node:assert/strict";
import { stepLabel } from "../src/chat/tools.ts";
import { changesBots } from "../src/lists/bots-state.ts";
import { changesDashboards, savesDashboard } from "../src/lists/dashboards-state.ts";

test("an app step reads as its tool, with a batch's count, live and saved alike", () => {
  // Composio's own summary of the arguments stays out of the chat.
  assert.equal(stepLabel("OUTLOOK_MOVE_MESSAGE", "[composio:outlook] outlook_move_message message_id=\"m1\""), "Outlook: move message");
  assert.equal(stepLabel("OUTLOOK_BATCH_MOVE_MESSAGES", "20 items"), "Outlook: batch move messages, 20 items");
  assert.equal(stepLabel("connect_app", "Connecting Fastmail…"), "Connecting Fastmail…");
  assert.equal(stepLabel("", ""), "Using a tool");
});

test("bots and dashboards refresh on a tool's name now and the one older servers send", () => {
  for (const name of ["bot_create", "create_bot"]) assert.ok(changesBots(name, true), name);
  for (const name of ["dashboard_save", "save_dashboard"]) assert.ok(savesDashboard(name, true), name);
  for (const name of ["dashboard_delete", "delete_dashboard"]) {
    assert.ok(changesDashboards(name, true), name);
    assert.ok(!savesDashboard(name, true), name);
  }
  assert.ok(!changesDashboards("dashboard_save", false));
  assert.equal(stepLabel("mcp_add", "Adding the MCP server Notes"), "Adding an MCP server");
});
