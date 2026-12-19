import test from "node:test";
import assert from "node:assert/strict";
import { blockedBy, moved, passingLine, providerRows, roleOf, routingChanged, routingProblem, toggleQuantization, withRole, type ModelEndpoint, type ProviderRouting } from "../src/settings/providers-state.ts";

const NONE: ProviderRouting = { zdr: null, quantizations: [], sort: null, allow_fallbacks: null, order: [], only: [], ignore: [] };
const endpoint = (provider: string, quantization: string, zdr: boolean | null = true, tools = true, input_price: number | null = 0.2): ModelEndpoint =>
  ({ provider, tag: `${provider.toLowerCase()}/${quantization}`, quantization, tools, zdr, input_price, output_price: 1, uptime: 99, context_length: 131_072 });

test("an endpoint is blocked by ignore, only, tools, retention and precision, in that order", () => {
  const fp4 = endpoint("Alpha", "fp4", false);
  assert.equal(blockedBy(fp4, NONE), null);
  assert.equal(blockedBy(fp4, { ...NONE, ignore: ["Alpha"], only: ["Beta"] }), "Ignored");
  assert.equal(blockedBy(fp4, { ...NONE, only: ["Beta"] }), "Not allowed");
  assert.equal(blockedBy(endpoint("Alpha", "fp8", true, false), NONE), "No tool calls");
  assert.equal(blockedBy(fp4, { ...NONE, zdr: true }), "Keeps prompts");
  // An unknown retention is not counted against it.
  assert.equal(blockedBy(endpoint("Alpha", "fp8", null), { ...NONE, zdr: true }), null);
  assert.equal(blockedBy(endpoint("Alpha", "mxfp4"), { ...NONE, quantizations: ["fp8", "fp4"] }), "mxfp4 not allowed");
  assert.equal(blockedBy(endpoint("Alpha", "unknown"), { ...NONE, quantizations: ["unknown"] }), null);
});

test("providers group their endpoints, preferred ones first in order", () => {
  const list = [endpoint("Zeta", "fp8"), endpoint("Alpha", "fp4", true, true, 0.5), endpoint("Alpha", "fp8", false, true, 0.1), endpoint("Mid", "fp16")];
  const routing: ProviderRouting = { ...NONE, zdr: true, quantizations: ["fp8"], order: ["Zeta"] };
  const rows = providerRows(list, routing);
  assert.deepEqual(rows.map(r => r.provider), ["Zeta", "Alpha", "Mid"]);
  const alpha = rows[1];
  assert.deepEqual([alpha?.quantizations, alpha?.input_price, alpha?.zdr, alpha?.passing, alpha?.total, alpha?.blocked], [["fp4", "fp8"], 0.1, true, 0, 2, "fp4 not allowed"]);
  assert.equal(rows[2]?.blocked, "fp16 not allowed");
  assert.equal(passingLine(rows), "1 of 4 endpoints pass these filters.");
  assert.match(passingLine(providerRows(list, { ...NONE, only: ["Nobody"] })), /None of 4/);
});

test("a provider takes one role at a time, and allowed ones are tried first", () => {
  let routing = withRole(NONE, "Alpha", "preferred");
  routing = withRole(routing, "Beta", "only");
  assert.deepEqual([routing.order, routing.only], [["Alpha", "Beta"], ["Beta"]]);
  assert.equal(roleOf(routing, "Beta"), "only");
  routing = withRole(routing, "Beta", "ignored");
  assert.deepEqual([routing.order, routing.only, routing.ignore], [["Alpha"], [], ["Beta"]]);
  assert.equal(roleOf(withRole(routing, "Beta", "any"), "Beta"), "any");
  assert.deepEqual(moved({ ...NONE, order: ["A", "B", "C"] }, "C", -1).order, ["A", "C", "B"]);
  assert.deepEqual(moved({ ...NONE, order: ["A", "B"] }, "A", -1).order, ["A", "B"]);
});

test("quantizations keep Beep's order, and a change is only a change of content", () => {
  const routing = { ...NONE, quantizations: toggleQuantization({ ...NONE, quantizations: ["bf16"] }, "fp8") };
  assert.deepEqual(routing.quantizations, ["fp8", "bf16"]);
  assert.deepEqual(toggleQuantization(routing, "fp8"), ["bf16"]);
  assert.equal(routingChanged({ ...NONE, quantizations: ["bf16", "fp8"] }, routing), false);
  assert.equal(routingChanged(NONE, { ...NONE, sort: "price" }), true);
});

test("a routing that allows and ignores the same provider cannot be saved", () => {
  assert.equal(routingProblem(NONE), "");
  assert.equal(routingProblem({ ...NONE, only: ["A"], ignore: ["A"] }), "A cannot be both allowed and ignored.");
});
