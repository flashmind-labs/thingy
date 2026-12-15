import test from "node:test";
import assert from "node:assert/strict";
import { chosen, choiceLabel, choiceValue, DEFAULT_CHOICE, modelChoices, typedModel, type OwnerModels } from "../src/settings/models-state.ts";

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
