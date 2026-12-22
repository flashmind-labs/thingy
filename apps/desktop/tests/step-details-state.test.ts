import test from "node:test";
import assert from "node:assert/strict";
import { doneLabel, stepDetail } from "../src/chat/tools.ts";
import { argumentsView, VALUE_MAX } from "../src/chat/step-details-state.ts";
import { endTool, giveArguments, type TurnStep } from "../src/chat/turn-steps-state.ts";

test("a step's row says what it searched or read", () => {
  assert.equal(stepDetail("web_search", '{"query":"ducat audit deposits"}'), "Searching “ducat audit deposits”");
  assert.equal(doneLabel(stepDetail("web_search", '{"query":"tea"}') ?? ""), "Searched “tea”");
  assert.equal(stepDetail("web_scrape", '{"url":"https://www.example.com/menu/"}'), "Reading example.com/menu");
  assert.equal(stepDetail("chat_search", '{"query":"flight"}'), "Searching “flight”");
  assert.equal(stepDetail("memory", '{"action":"recall","query":"tea"}'), "Recalling “tea”");
  assert.equal(stepDetail("GMAIL_SEND_EMAIL", '{"to":"a@b.c","subject":"Lunch"}'), "Gmail: send email “Lunch”");
});

test("arguments show a line each, long values cut", () => {
  const view = argumentsView(JSON.stringify({ query: "tea", limit: 5, body: "x".repeat(VALUE_MAX * 2) }));
  assert.equal(view.kind, "lines");
  if (view.kind !== "lines") return;
  assert.deepEqual(view.lines.slice(0, 2), [{ key: "query", value: "tea" }, { key: "limit", value: "5" }]);
  assert.equal(Array.from(view.lines[2].value).length, VALUE_MAX);
  assert.deepEqual(argumentsView("not json"), { kind: "text", text: "not json" });
  assert.deepEqual(argumentsView(null), { kind: "none" });
  assert.deepEqual(argumentsView("{}"), { kind: "none" });
});

test("a finished call keeps its output and takes its arguments once listed", () => {
  const steps: TurnStep[] = [{ kind: "tool", step: { id: "a", name: "web_search", label: "Searching the web", state: "run", agent: null, args: null, output: null } }];
  endTool(steps, "a", true, "[1,2]");
  assert.equal(giveArguments(steps, new Map([["a", '{"query":"tea"}']])), true);
  assert.equal(giveArguments(steps, new Map([["a", '{"query":"tea"}']])), false);
  const step = steps[0].kind === "tool" ? steps[0].step : null;
  assert.deepEqual(step && { output: step.output, args: step.args, state: step.state }, { output: "[1,2]", args: '{"query":"tea"}', state: "ok" });
});
