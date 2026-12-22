import test from "node:test";
import assert from "node:assert/strict";
import {
  hostGroups,
  matching,
  reasonLine,
  reordered,
  roleOf,
  routingProblem,
  summary,
  whyOut,
  withRole,
  type ModelEndpoint,
  type ProviderRouting,
} from "../src/settings/providers-state.ts";

const NONE: ProviderRouting = { zdr: null, quantizations: [], sort: null, allow_fallbacks: null, order: [], only: [], ignore: [] };
const endpoint = (provider: string, quantization: string, zdr: boolean | null = true, tools = true, input_price: number | null = 0.2): ModelEndpoint =>
  ({ provider, tag: `${provider.toLowerCase()}/${quantization}`, quantization, tools, zdr, input_price, output_price: 1, uptime: 99, context_length: 131_072 });

test("an endpoint is kept out by skip, only, tools, precision and retention, all at once", () => {
  const fp4 = endpoint("Alpha", "fp4", false);
  assert.deepEqual(whyOut(fp4, NONE, true), []);
  assert.deepEqual(whyOut(fp4, { ...NONE, ignore: ["Alpha"], only: ["Beta"] }, true), ["Skipped", "Not in Only"]);
  assert.deepEqual(whyOut(endpoint("Alpha", "fp8", true, false), NONE, true), ["No tool calls"]);
  // A model whose jobs send no tools, such as an embedding model, takes any endpoint.
  assert.deepEqual(whyOut(endpoint("Alpha", "fp8", true, false), NONE, false), []);
  assert.deepEqual(whyOut(fp4, { ...NONE, zdr: true, quantizations: ["fp8"] }, true), ["fp4", "keeps data"]);
  assert.equal(reasonLine(["fp4", "keeps data"]), "fp4, keeps data");
  assert.equal(reasonLine(["precision unknown"]), "Precision unknown");
});

test("hosts fall in three groups: preferred in order, passing, then filtered out", () => {
  const routing = { ...NONE, zdr: true, quantizations: ["fp8" as const], order: ["Gamma", "Alpha"] };
  const groups = hostGroups([endpoint("Alpha", "fp8"), endpoint("Beta", "fp8", true, true, 0.1), endpoint("Gamma", "fp4"), endpoint("Delta", "fp8", false), endpoint("Echo", "fp8", true, true, 0.05)], routing, true);
  const names = (rows: typeof groups.preferred) => rows.map(row => row.label);
  assert.deepEqual(names(groups.preferred), ["Gamma", "Alpha"]);
  assert.deepEqual(names(groups.passing), ["Beta", "Echo"]);
  assert.deepEqual(names(groups.out), ["Delta"]);
  // Sorted by price, the cheaper passing host comes first.
  assert.deepEqual(names(hostGroups([endpoint("Beta", "fp8", true, true, 0.1), endpoint("Echo", "fp8", true, true, 0.05)], { ...routing, sort: "price" }, true).passing), ["Echo", "Beta"]);
  assert.deepEqual(summary(groups, { ...routing, allow_fallbacks: false }), { count: "3 of 5 hosts pass", detail: "fp8 · zero retention · Gamma, then Alpha · fallbacks off" });
  assert.deepEqual(names(matching(groups.passing, "ech")), ["Echo"]);
});

test("Prefer adds to the order, Only to only, Skip to ignore, and a drop moves within the order", () => {
  const preferred = withRole(NONE, "A", "preferred");
  assert.deepEqual(preferred.order, ["A"]);
  assert.equal(roleOf(preferred, "A"), "preferred");
  const only = withRole(preferred, "B", "only");
  assert.deepEqual([only.order, only.only], [["A", "B"], ["B"]]);
  const skipped = withRole(only, "B", "ignored");
  assert.deepEqual([skipped.order, skipped.only, skipped.ignore], [["A"], [], ["B"]]);
  assert.deepEqual(withRole(skipped, "B", "any").ignore, []);
  const three = { ...NONE, order: ["A", "B", "C"] };
  assert.deepEqual(reordered(three, "C", 0).order, ["C", "A", "B"]);
  assert.deepEqual(reordered(three, "A", 2).order, ["B", "C", "A"]);
  assert.equal(reordered(three, "Z", 0), three);
  assert.equal(routingProblem({ ...NONE, only: ["A"], ignore: ["A"] }), "A cannot be both in Only and skipped.");
});
