import test from "node:test";
import assert from "node:assert/strict";
import { DESCRIBED, doneLabel, stepDetail, stepLabel, toolLabel } from "../src/chat/tools.ts";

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

test("device tools show the server's words, and the tools before them still read in older chats", () => {
  for (const name of ["run_command", "command_session", "read_file", "send_file"]) {
    assert.ok(DESCRIBED.has(name), name);
  }
  assert.equal(stepLabel("run_command", "Running ls on Sam's Mac"), "Running ls on Sam's Mac");
  assert.equal(stepLabel("command_session", "Typing into server-1"), "Typing into server-1");
  assert.equal(stepDetail("run_command", JSON.stringify({ command: "curl -s https://example.test/api" })), "Running curl -s https://example.test/api");
  assert.equal(toolLabel("run_command"), "Running a command");
  assert.equal(toolLabel("command_session"), "Using a command session");
  assert.equal(toolLabel("read_file"), "Reading a file");
  for (const name of ["mac_run_command", "server_run_command", "mac_save_file", "server_save_file", "attach_file", "mac_brew_install"]) {
    assert.notEqual(toolLabel(name), name, name);
  }
});

test("MCP calls show the server name and action", () => {
  assert.equal(stepLabel("MCP_NOTES_LIST_APPS", null), "Notes: list apps");
  assert.equal(toolLabel("MCP_MY-NOTES_SEARCH_PAGES"), "My-notes: search pages");
});
