import test from "node:test";
import assert from "node:assert/strict";
import type { ThinkingLevel } from "../src/chat/thinking-state.ts";
import { currentModel, defaultLabel, formatContext, formatPrice, groupHeading, isCurrent, testLine, makerLogo, modelDetails, optionModel, pickerOptions, pricePair, searchModels, typedModel, pickableUses, settingOf, thinkingChoices, thinkingLabel, type ListedModel, type OwnerModels } from "../src/settings/models-state.ts";

const models = (picked: string | null): OwnerModels => ({
  can_change: true,
  chat: { model: picked ?? "deepseek/flash", default: "deepseek/flash", picked: picked !== null, thinking: null, default_thinking: null },
  voice: { model: "deepseek/flash", default: "deepseek/flash", picked: false, thinking: null, default_thinking: null },
  background: null,
  suggested: ["deepseek/flash", "google/fast"],
  jobs: [],
});

test("a typed id is an OpenRouter vendor/model or ChatGPT openai:slug id, and decisions also allow ~aliases and jev-*", () => {
  assert.deepEqual(typedModel("  vendor/model "), { ok: true, id: "vendor/model" });
  assert.deepEqual(typedModel("openrouter:vendor/model"), { ok: true, id: "vendor/model" });
  assert.deepEqual(typedModel("openai:gpt-6.2-sol"), { ok: true, id: "openai:gpt-6.2-sol" });
  assert.equal(typedModel("openai:gpt-6.2-sol", true).ok, false);
  assert.deepEqual(typedModel("~typesafe/jev-latest", true), { ok: true, id: "~typesafe/jev-latest" });
  assert.deepEqual(typedModel("jev-1.16", true), { ok: true, id: "jev-1.16" });
  for (const bad of ["", "model", "vendor/", "vendor/a b", "openai:", "openai:a b"]) assert.equal(typedModel(bad).ok, false, bad);
});

const listed = (id: string, name: string, extra: Partial<ListedModel> = {}): ListedModel => ({
  id, name, context_length: 128_000, input_price: 0.25, output_price: 1, images: false, audio: false, suggested: false, first_token_ms: null, reasoning: null, ...extra,
});

test("searching finds a model by any part of its id or name", () => {
  const models = [listed("openai/gpt-6.3-astra", "OpenAI: GPT-6.3 Astra"), listed("deepseek/flash", "DeepSeek: Flash")];
  assert.deepEqual(searchModels(models, "astra").map(model => model.id), ["openai/gpt-6.3-astra"]);
  assert.deepEqual(searchModels(models, "OPENAI 6.3").map(model => model.id), ["openai/gpt-6.3-astra"]);
  assert.equal(searchModels(models, "  ").length, 2);
  assert.equal(searchModels(models, "astra flash").length, 0);
});

test("a listed model shows its prices, context and what it reads", () => {
  assert.equal(modelDetails(listed("v/m", "M", { images: true })), "$0.25 in, $1.00 out per M · 128K context · reads images");
  assert.equal(modelDetails(listed("v/m", "M", { input_price: 0, output_price: null, context_length: 1_048_576 })), "free in, ? out per M · 1M context");
  assert.equal(formatPrice(0.075), "$0.075");
  assert.equal(formatContext(null), "");
});

const catalog = [
  listed("deepseek/flash", "DeepSeek: Flash", { suggested: true }),
  listed("openai/gpt-6.3-astra", "OpenAI: GPT-6.3 Astra"),
  listed("vendor/custom", "Vendor: Custom"),
];

test("a picker lists the server's own first, then every listed model", () => {
  const { options, more } = pickerOptions(models(null), "chat", catalog, "");
  assert.deepEqual(options.map(optionModel), [null, "deepseek/flash", "openai/gpt-6.3-astra", "vendor/custom"]);
  assert.equal(more, 0);
  assert.equal(isCurrent(models(null), "chat", options[0]), true);
  assert.equal(isCurrent(models("vendor/custom"), "chat", options[3]), true);
  assert.equal(isCurrent(models("vendor/custom"), "chat", options[0]), false);
});

test("typing narrows the picker, and an unlisted id is offered last", () => {
  assert.deepEqual(pickerOptions(models(null), "chat", catalog, "astra").options.map(optionModel), ["openai/gpt-6.3-astra"]);
  assert.deepEqual(pickerOptions(models(null), "chat", catalog, "default").options.map(optionModel), [null]);
  const typed = pickerOptions(models(null), "chat", catalog, "vendor/new-one").options;
  assert.deepEqual(typed, [{ kind: "typed", id: "vendor/new-one" }]);
  // A listed id is not offered twice.
  assert.deepEqual(pickerOptions(models(null), "chat", catalog, "vendor/custom").options.map(optionModel), ["vendor/custom"]);
});

test("without a list from the server the suggested ids stand in", () => {
  const { options } = pickerOptions(models(null), "voice", null, "");
  assert.deepEqual(options.map(optionModel), [null, "deepseek/flash", "google/fast"]);
  assert.equal(currentModel(models("vendor/x"), "chat", null).name, "vendor/x");
  assert.equal(currentModel(models("openai/gpt-6.3-astra"), "chat", catalog).name, "OpenAI: GPT-6.3 Astra");
  assert.equal(pricePair(catalog[0]), "in $0.25 · out $1.00");
});

test("the unsearched list heads ChatGPT plan, recommended models, and then all the others", () => {
  const { options } = pickerOptions(models(null), "chat", catalog, "");
  assert.deepEqual(options.map((_, index) => groupHeading(options, index, "")), [null, "Recommended", "All models", null]);
  assert.equal(groupHeading(options, 1, "flash"), null);
  const withChatGpt = [listed("openai:gpt-6.2-sol", "ChatGPT: GPT-6.2 Sol", { suggested: true }), ...catalog];
  const mixed = pickerOptions(models(null), "chat", withChatGpt, "").options;
  assert.deepEqual(mixed.map((_, index) => groupHeading(mixed, index, "")), [null, "ChatGPT plan", "Recommended", "All models", null]);
});

test("a model shows its maker's logo by vendor, none for an unknown one, and a test reads in a line", () => {
  assert.equal(makerLogo("openai/gpt-6"), "openai");
  assert.equal(makerLogo("openai:gpt-6.2-sol"), "openai");
  assert.equal(makerLogo("~anthropic/claude"), "claude");
  assert.equal(makerLogo("x-ai/grok-5"), "xai");
  assert.equal(makerLogo("google/gemini-3-pro"), "gemini");
  assert.equal(makerLogo("google/gemma-4-27b"), "gemma");
  assert.equal(makerLogo("unknown-lab/model"), null);
  assert.equal(makerLogo("constructor/model"), null);
  assert.equal(testLine({ ok: true, first_token_ms: 412, total_ms: 650, error: null }), "Works: answered in 0.65 s, first words after 0.41 s.");
  assert.equal(testLine({ ok: false, first_token_ms: null, total_ms: 90, error: "x does not work here." }), "x does not work here.");
});

const withJobs = (): OwnerModels => {
  const own = (model: string, picked: boolean, thinking: ThinkingLevel | null = null) => ({ model, default: "deepseek/flash", picked, thinking, default_thinking: "low" as const });
  return {
    ...models(null),
    background: own("deepseek/flash", false),
    jobs: [
      { job: "helpers", follows: "chat", setting: own("deepseek/flash", false) },
      { job: "chat", follows: null, setting: own("deepseek/flash", false) },
      { job: "sub_agents", follows: "chat", setting: own("openai/gpt-6.3-astra", true, "high") },
      { job: "event_triage", follows: "background", setting: own("deepseek/flash", false) },
    ],
  };
};

test("a server with per-job picks lists its jobs in Settings' order, each with its own setting", () => {
  const listed = withJobs();
  assert.deepEqual(pickableUses(listed).map(job => job.title), ["Chat", "Sub-agents", "Event triage", "Small helpers"]);
  assert.equal(settingOf(listed, "sub_agents").model, "openai/gpt-6.3-astra");
  assert.deepEqual(pickableUses({ ...models(null), background: models(null).chat }).map(job => job.use), ["chat", "voice", "background"]);
  assert.equal(pickableUses(models(null)).length, 2);
});

test("a job that follows another offers to run as that one does", () => {
  const listed = withJobs();
  assert.equal(defaultLabel(listed, "helpers"), "Same as Chat");
  assert.equal(defaultLabel(listed, "event_triage"), "Same as Memory keeper");
  assert.equal(defaultLabel(listed, "chat"), "Server default");
  const { options } = pickerOptions(listed, "helpers", catalog, "same as");
  assert.deepEqual(options.map(optionModel), [null]);
  assert.equal(isCurrent(listed, "sub_agents", options[0]), false);
});

test("a job's thinking offers its default and only the levels its model supports", () => {
  const jobs = withJobs();
  const thinks = [listed("deepseek/flash", "DeepSeek: Flash", { reasoning: true }), listed("openai/gpt-6.3-astra", "Astra", { reasoning: false })];
  assert.deepEqual(thinkingChoices(jobs, "helpers", thinks).map(choice => choice.pick), ["default", "off", "low", "medium", "high"]);
  assert.equal(thinkingChoices(jobs, "helpers", thinks)[0]?.hint, "Low, as Chat thinks");
  // Astra cannot think: Off, and the level picked now so it still shows.
  assert.deepEqual(thinkingChoices(jobs, "sub_agents", thinks).map(choice => choice.pick), ["default", "off", "high"]);
  assert.equal(thinkingLabel(jobs, "sub_agents"), "High");
  assert.equal(thinkingLabel(jobs, "helpers"), "Low (default)");
});
