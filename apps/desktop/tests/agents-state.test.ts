import test from "node:test";
import assert from "node:assert/strict";
import { foldsAgents, nowLine, tally } from "../src/chat/agents-state.ts";

test("the head counts agents by how they stand", () => {
  assert.equal(tally(["ok", "run", "run"]), "1 done, 2 running");
  assert.equal(tally(["bad", "stop"]), "1 failed, 1 stopped");
});

test("only several agents that all ended well fold", () => {
  assert.equal(foldsAgents(["ok", "ok"]), true);
  assert.equal(foldsAgents(["ok"]), false);
  assert.equal(foldsAgents(["ok", "bad"]), false);
});

test("an agent's line is its latest call while it runs, then its report", () => {
  const calls = [{ label: "Searching", state: "ok" as const }, { label: "Reading", state: "run" as const }];
  assert.equal(nowLine("run", null, calls), "Reading");
  assert.equal(nowLine("run", null, []), "Starting");
  assert.equal(nowLine("ok", "\nFound three.\nMore.", calls), "Found three.");
  assert.equal(nowLine("stop", "The agent was stopped.", calls), "Stopped");
});
