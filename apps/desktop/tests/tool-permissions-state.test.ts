import test from "node:test";
import assert from "node:assert/strict";
import { allowedTools, chooseTool, fromPermissions, groupTools, needsConfirm, stateOf, type AppTools } from "../src/settings/tool-permissions-state.ts";

const tools: AppTools = { level: "ask", tools: [
  { tool: "READ", name: "READ", label: "Read", kind: "reads", allowed: true },
  { tool: "EDIT", name: "EDIT", label: "Edit", kind: "acts", allowed: false },
  { tool: "DROP", name: "DROP", label: "Drop", kind: "destroys", allowed: false },
] };
const [read, edit, drop] = tools.tools;

test("tools group by what they do, actions before reads", () => {
  assert.deepEqual(groupTools(tools).map(group => group.title), ["Asks first", "Always asks", "Runs without asking"]);
});

test("a tool's state follows the app's level and the user's pick", () => {
  if (!read || !edit || !drop) throw new Error("fixture");
  assert.equal(stateOf(tools, read), "allow");
  assert.equal(stateOf(tools, edit), "ask");
  assert.equal(stateOf({ ...tools, level: "allow" }, edit), "allow");
  assert.equal(stateOf({ ...tools, level: "read" }, edit), "off");
  assert.equal(stateOf({ ...tools, level: "read" }, read), "allow");
});

test("only letting a tool that sends or deletes run needs a confirm", () => {
  if (!edit || !drop) throw new Error("fixture");
  assert.equal(needsConfirm(tools, drop, "allow"), true);
  assert.equal(needsConfirm(tools, drop, "ask"), false);
  assert.equal(needsConfirm(tools, edit, "allow"), false);
  assert.equal(needsConfirm({ ...tools, level: "allow" }, drop, "allow"), false);
});

test("choosing saves picks, and asking under allow keeps the others allowed", () => {
  assert.deepEqual(allowedTools(chooseTool(tools, "EDIT", "allow")), ["EDIT"]);
  const fromAllow = chooseTool({ ...tools, level: "allow" }, "EDIT", "ask");
  assert.equal(fromAllow.level, "ask");
  assert.deepEqual(allowedTools(fromAllow), ["DROP"]);
  assert.equal(chooseTool({ ...tools, level: "read" }, "EDIT", "allow").level, "read");
});

test("an older server's actions all ask first", () => {
  const old = fromPermissions({ level: "ask", actions: [{ tool: "SEND", label: "Send", allowed: true }] });
  assert.deepEqual(old.tools.map(tool => [tool.kind, tool.allowed]), [["acts", true]]);
});
