import test from "node:test";
import assert from "node:assert/strict";
import type { ThinkingLevel } from "../src/chat/thinking-state.ts";
import { defaultLabel, groupHeading, isCurrent, makerLogo, optionModel, pickerOptions, providerLabel, typedModel, thinkingChoices, thinkingLabel, type ListedModel, type OwnerModels } from "../src/settings/models-state.ts";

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
  assert.deepEqual(typedModel("google:gemini-decision-2", true), { ok: true, id: "google:gemini-decision-2" });
  assert.equal(typedModel("google:gemini-decision-2").ok, false);
  assert.equal(typedModel("google:", true).ok, false);
  for (const bad of ["", "model", "vendor/", "vendor/a b", "openai:", "openai:a b"]) assert.equal(typedModel(bad).ok, false, bad);
});

const listed = (id: string, name: string, extra: Partial<ListedModel> = {}): ListedModel => ({
  id, name, context_length: 128_000, input_price: 0.25, output_price: 1, images: false, audio: false, suggested: false, first_token_ms: null, reasoning: null, ...extra,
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

test("a decision model on the Google key is told apart from the same one on OpenRouter", () => {
  const options = [listed("google:gemini-decision-2", "Google: Gemini Decision 2 (your Google key)", { suggested: true }), listed("google/gemini-decision-2", "Google: Gemini Decision 2", { suggested: true })]
    .map(model => ({ kind: "listed" as const, model }));
  assert.deepEqual(options.map((_, index) => groupHeading(options, index, "")), ["Google key", "Recommended"]);
  assert.deepEqual(options.map(({ model }) => providerLabel(model.id)), ["Google", "OpenRouter"]);
  assert.equal(makerLogo("google:gemini-decision-2"), "gemini");
});
