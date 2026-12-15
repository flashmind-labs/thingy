import test from "node:test";
import assert from "node:assert/strict";
import { chosen, choiceLabel, choiceValue, DEFAULT_CHOICE, formatContext, formatPrice, modelChoices, modelDetails, searchModels, sortModels, typedModel, type ListedModel, type OwnerModels } from "../src/settings/models-state.ts";

const models = (picked: string | null): OwnerModels => ({
  can_change: true,
  chat: { model: picked ?? "deepseek/flash", default: "deepseek/flash", picked: picked !== null },
  voice: { model: "deepseek/flash", default: "deepseek/flash", picked: false },
  suggested: ["deepseek/flash", "google/fast"],
});

test("the server's own model comes first, then the suggested ones", () => {
  const choices = modelChoices(models(null), "chat");
  assert.deepEqual(choices.map(choiceValue), [DEFAULT_CHOICE, "deepseek/flash", "google/fast"]);
  assert.equal(choiceLabel(choices[0]), "Server default (deepseek/flash)");
  assert.equal(chosen(models(null), "chat"), DEFAULT_CHOICE);
});

test("a model typed in shows among the choices once picked", () => {
  const m = models("vendor/custom");
  assert.deepEqual(modelChoices(m, "chat").map(choiceValue), [DEFAULT_CHOICE, "deepseek/flash", "google/fast", "vendor/custom"]);
  assert.equal(chosen(m, "chat"), "vendor/custom");
  // A suggested pick is not listed twice.
  assert.equal(modelChoices(models("google/fast"), "chat").length, 3);
  assert.equal(chosen(m, "voice"), DEFAULT_CHOICE);
});

test("a typed id is an OpenRouter vendor/model id", () => {
  assert.deepEqual(typedModel("  vendor/model "), { ok: true, id: "vendor/model" });
  assert.deepEqual(typedModel("openrouter:vendor/model"), { ok: true, id: "vendor/model" });
  for (const bad of ["", "model", "vendor/", "vendor/a b"]) assert.equal(typedModel(bad).ok, false, bad);
});

const listed = (id: string, name: string, extra: Partial<ListedModel> = {}): ListedModel => ({
  id, name, context_length: 128_000, input_price: 0.25, output_price: 1, images: false, audio: false, suggested: false, ...extra,
});

test("the suggested models come first, fastest first, then the rest by name", () => {
  const models = [listed("z/alpha", "Zed: Alpha"), listed("google/fast", "Google: Fast"), listed("a/beta", "Aye: Beta"), listed("deepseek/flash", "DeepSeek: Flash")];
  assert.deepEqual(sortModels(models, ["deepseek/flash", "google/fast"]).map(model => model.id), ["deepseek/flash", "google/fast", "a/beta", "z/alpha"]);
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
