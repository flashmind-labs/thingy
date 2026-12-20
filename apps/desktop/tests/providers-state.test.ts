import test from "node:test";
import assert from "node:assert/strict";
import {
  hostGroups, matching, modelCards, precisionLine, reasonLine, reordered, roleOf, routingProblem, servedLine, sharedNote, summary, toggleQuantization, whyOut, withRole,
  type ModelEndpoint, type ProviderRouting, type RoutedModels,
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

test("every endpoint is listed, a host with several shows each by tag", () => {
  const groups = hostGroups([endpoint("Alpha", "fp8"), endpoint("Alpha", "fp4"), ...Array.from({ length: 60 }, (_, i) => endpoint(`Host${i}`, "fp8"))], NONE, true);
  assert.equal(groups.preferred.length + groups.passing.length + groups.out.length, 62);
  assert.ok(groups.passing.some(row => row.label === "Alpha (alpha/fp4)"));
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

test("precision reads as a range when it is one", () => {
  assert.equal(precisionLine([]), "any precision");
  assert.equal(precisionLine(["fp8", "fp16", "bf16", "fp32"]), "fp8 or better");
  assert.equal(precisionLine(["fp8", "fp16", "bf16", "fp32", "unknown"]), "fp8 or better, or unknown");
  assert.equal(precisionLine(["fp8", "bf16"]), "fp8, bf16");
  assert.deepEqual(toggleQuantization({ ...NONE, quantizations: ["fp16"] }, "fp8"), ["fp8", "fp16"]);
});

test("cards group jobs by model, and the footer counts calls per host", () => {
  const routed: RoutedModels = {
    uses: [
      { purpose: "chat", label: "Chat", model: "ds/flash", name: "DeepSeek V4.1 Flash", tools: true },
      { purpose: "live", label: "Live voice", model: "ds/flash", name: "DeepSeek V4.1 Flash", tools: true },
      { purpose: "background", label: "Memory keeper", model: "ds/flash", name: "DeepSeek V4.1 Flash", tools: true },
      { purpose: "background", label: "Event triage", model: "ds/flash", name: "DeepSeek V4.1 Flash", tools: true },
      { purpose: "background", label: "Screen picker", model: "oss/pick", name: "Picker", tools: false },
      { purpose: "embeddings", label: "Memory search", model: "google/gemini-embedding-2", name: "Gemini Embedding 2", tools: false },
    ],
    served: [],
  };
  const cards = modelCards(routed);
  assert.deepEqual(cards.map(card => [card.model, card.tags, card.tools]), [
    ["ds/flash", ["Chat", "Live voice", "Background"], true],
    ["oss/pick", ["Screen picker"], false],
    ["google/gemini-embedding-2", ["Memory search"], false],
  ]);
  assert.equal(sharedNote(cards[0]!), "These settings belong to the model, so all 3 jobs above share them.");
  assert.equal(sharedNote(cards[2]!), null);
  assert.equal(servedLine({ model: "ds/flash", hosts: [{ provider: "Cohere", calls: 212 }, { provider: "Parasail", calls: 1 }], calls: 213, last: "Cohere" }), "Last 24 h: Cohere 212 calls · Parasail 1 call · nothing else");
  assert.equal(servedLine(null), "Last 24 h: no calls.");
});
