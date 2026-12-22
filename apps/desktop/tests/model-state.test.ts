import test from "node:test";
import assert from "node:assert/strict";
import {
  adoptModel,
  chatModelHeading,
  chatModelRows,
  chatModelRowValue,
  chatModelTooltip,
  chooseModel,
  initialPickerProvider,
  modelOverrideOf,
  modelPillView,
  NO_MODEL_PICKS,
  parseModelPicks,
  placeModelPicker,
  providerOfModel,
  providerRailItems,
  shortModelName,
} from "../src/chat/model-state.ts";
import type { ListedModel } from "../src/settings/models-state.ts";

const sampleModels: ListedModel[] = [
  { id: "openai/gpt-6.3-astra", name: "OpenAI: GPT-6.3 Astra", context_length: 400_000, input_price: 1.25, output_price: 10, images: true, audio: false, suggested: true, first_token_ms: 400, reasoning: true },
  { id: "anthropic/claude-sonnet-5-6", name: "Anthropic: Claude Sonnet 5.6", context_length: 200_000, input_price: 2, output_price: 10, images: true, audio: false, suggested: false, first_token_ms: null, reasoning: true },
  { id: "google/flash-plain", name: "Google: Flash Plain", context_length: 128_000, input_price: 0.1, output_price: 0.4, images: false, audio: false, suggested: false, first_token_ms: 250, reasoning: false },
];

test("a chat follows Settings' model until switched, and can switch across turns", () => {
  const def = "openai/gpt-6.3-astra";
  assert.equal(modelOverrideOf(NO_MODEL_PICKS, "chat-a"), null);

  const switched = chooseModel(NO_MODEL_PICKS, "chat-a", "anthropic/claude-sonnet-5.6", def);
  assert.equal(modelOverrideOf(switched, "chat-a"), "anthropic/claude-sonnet-5.6");
  assert.equal(modelOverrideOf(switched, "chat-b"), null);

  const next = chooseModel(switched, "chat-a", "google/gemini-helium", def);
  assert.equal(modelOverrideOf(next, "chat-a"), "google/gemini-helium");

  const back = chooseModel(next, "chat-a", def, def);
  assert.equal(modelOverrideOf(back, "chat-a"), null);
  assert.deepEqual(back.chats, {});
});

test("a new chat adopts a pre-picked model and resets fresh for the next new chat", () => {
  const picked = chooseModel(NO_MODEL_PICKS, null, "anthropic/claude-sonnet-5.6", "openai/gpt-6.3-astra");
  assert.equal(modelOverrideOf(picked, null), "anthropic/claude-sonnet-5.6");

  const begun = adoptModel(picked, "chat-1");
  assert.equal(modelOverrideOf(begun, "chat-1"), "anthropic/claude-sonnet-5.6");
  assert.equal(modelOverrideOf(begun, null), null);
});

test("stored model picks parse safely and shortModelName formats names like Beep", () => {
  const picks = adoptModel(chooseModel(NO_MODEL_PICKS, null, "anthropic/claude-sonnet-5.6", null), "chat-1");
  assert.deepEqual(parseModelPicks(JSON.stringify(picks)), picks);
  assert.deepEqual(parseModelPicks(null), NO_MODEL_PICKS);
  assert.deepEqual(parseModelPicks("bad json"), NO_MODEL_PICKS);
  assert.equal(shortModelName("OpenAI: GPT-6.3 Astra"), "GPT 6.3 Astra");
  assert.equal(shortModelName("ChatGPT: GPT-6.3-Astra"), "GPT 6.3 Astra");
  assert.equal(shortModelName("ChatGPT: GPT-6.1 Terra"), "GPT 6.1 Terra");
  assert.equal(shortModelName("ChatGPT: GPT-6-Sol"), "GPT 6 Sol");
  assert.equal(shortModelName("openai:gpt-6.2-sol"), "GPT 6.2 Sol");
  assert.equal(shortModelName("anthropic/claude-sonnet-5.6"), "Claude Sonnet 5.6");
  assert.equal(shortModelName("OpenAI: GPT-4o (2024-11-20)"), "GPT 4o (2024-11-20)");
  assert.equal(shortModelName("openai/gpt-oss-120b"), "GPT OSS 120B");
  assert.equal(shortModelName("openai/o3-mini"), "o3 Mini");
});

test("chatModelRows lists Default first, supports normalized and thinking-level searches, and allows typed ids", () => {
  const empty = chatModelRows(sampleModels, sampleModels[0], "");
  assert.equal(empty.rows[0].kind, "default");
  assert.equal(empty.rows[0].label, "Default");
  assert.equal(empty.rows[0].note, "GPT 6.3 Astra");
  assert.equal(chatModelHeading(empty.rows, 1, ""), "Recommended");
  assert.equal(chatModelHeading(empty.rows, 2, ""), "All models");
  assert.equal(chatModelRowValue(empty.rows[0]), null);
  assert.match(chatModelTooltip(empty.rows[1]), /openai\/gpt-6\.3-astra.*in \$1\.25 · out \$10\.00/);

  // Dash/dot normalization: "5.6" matches "claude-sonnet-5-6".
  const dotted = chatModelRows(sampleModels, sampleModels[0], "sonnet 5.6");
  assert.equal(dotted.rows.length, 1);
  assert.equal(dotted.rows[0].label, "Claude Sonnet 5.6");

  // Combined model + thinking search (Beep-style).
  const leveled = chatModelRows(sampleModels, sampleModels[0], "sonnet high");
  assert.equal(leveled.rows.length, 1);
  assert.equal(leveled.rows[0].label, "Claude Sonnet 5.6 · High");
  assert.equal(leveled.rows[0].thinking, "high");

  // Non-reasoning model is excluded from high thinking search, allowed for off.
  assert.equal(chatModelRows(sampleModels, sampleModels[0], "flash high").rows.length, 0);
  const flashOff = chatModelRows(sampleModels, sampleModels[0], "flash off");
  assert.equal(flashOff.rows.length, 1);
  assert.equal(flashOff.rows[0].thinking, "off");

  // Unlisted vendor/model can be picked directly.
  const custom = chatModelRows(sampleModels, sampleModels[0], "acme/custom-1");
  assert.equal(custom.rows.length, 1);
  assert.equal(custom.rows[0].kind, "typed");
  assert.equal(chatModelRowValue(custom.rows[0]), "acme/custom-1");
});

test("ChatGPT plan models stay clean under their heading and label source when searching", () => {
  const mixed: ListedModel[] = [
    { ...sampleModels[0], id: "openai:gpt-6.3-astra", name: "ChatGPT: GPT-6.3-Astra", input_price: null, output_price: null },
    { ...sampleModels[0], id: "openai:gpt-6.1-terra", name: "ChatGPT: GPT-6.1 Terra", input_price: null, output_price: null },
    sampleModels[0],
    { ...sampleModels[0], id: "openai/gpt-6.1-terra", name: "OpenAI: GPT-6.1 Terra", suggested: false },
  ];

  // Unsearched: section headings already separate ChatGPT plan from OpenRouter.
  const unsearched = chatModelRows(mixed, mixed[0], "");
  const listed = unsearched.rows.filter(row => row.kind === "listed");
  assert.deepEqual(listed.map(row => [row.label, row.note]), [
    ["GPT 6.3 Astra", ""],
    ["GPT 6.1 Terra", ""],
    ["GPT 6.3 Astra", ""],
    ["GPT 6.1 Terra", ""],
  ]);

  // Searched: headings are hidden, so duplicates label ChatGPT plan vs OpenRouter.
  const searched = chatModelRows(mixed, mixed[0], "terra");
  assert.deepEqual(searched.rows.map(row => [row.label, row.note]), [
    ["GPT 6.1 Terra", "ChatGPT plan"],
    ["GPT 6.1 Terra", "OpenRouter"],
  ]);
});

test("modelPillView and placeModelPicker compute combined label and popover geometry", () => {
  const defPill = modelPillView("GPT-6.3 Astra", false, "medium", false, true);
  assert.equal(defPill.ariaLabel, "Model: GPT-6.3 Astra (default), Thinking: Medium (default)");
  assert.equal(defPill.thinkingText, "Medium");
  assert.equal(defPill.modelPicked, false);
  assert.equal(defPill.thinkingPicked, false);

  const pickedPill = modelPillView("Claude Sonnet 5.6", true, "high", true, true);
  assert.equal(pickedPill.ariaLabel, "Model: Claude Sonnet 5.6, Thinking: High");
  assert.equal(pickedPill.modelPicked, true);
  assert.equal(pickedPill.thinkingPicked, true);

  const above = placeModelPicker({ top: 500, left: 600, width: 160, height: 28 }, { width: 540, height: 360 }, { width: 1000, height: 700 });
  assert.equal(above.top, 500 - 6 - 360);
  assert.equal(above.left, 600 + 160 - 540);
  assert.equal(above.maxHeight, null);

  const clamped = placeModelPicker({ top: 100, left: 40, width: 140, height: 28 }, { width: 540, height: 360 }, { width: 800, height: 300 });
  assert.equal(clamped.left, 8);
  assert.equal(clamped.maxHeight, 158);
});

test("provider rail filters model rows by provider and selects initial tab from active model", () => {
  const cgModel: ListedModel = {
    id: "openai:gpt-6.2-sol",
    name: "ChatGPT: GPT-6.2 Sol",
    context_length: 272_000,
    input_price: null,
    output_price: null,
    images: true,
    audio: false,
    suggested: true,
    first_token_ms: null,
    reasoning: true,
  };
  const all = [cgModel, ...sampleModels];
  assert.equal(providerOfModel("openai:gpt-6.2-sol"), "chat_gpt");
  assert.equal(providerOfModel("openai/gpt-6.3-astra"), "open_router");

  const rail = providerRailItems({
    can_change: true,
    needs_setup: false,
    chatgpt_connected: true,
    chatgpt_email: "person@example.com",
    chatgpt_plan: "pro",
    chatgpt_usage_url: "https://chatgpt.com/settings/usage",
    openrouter_connected: true,
    openrouter_source: "oauth",
    embeddings_enabled: true,
  }, all);
  assert.deepEqual(rail, [
    { id: "chat_gpt", label: "ChatGPT", enabled: true },
    { id: "open_router", label: "OpenRouter", enabled: true },
  ]);
  assert.equal(initialPickerProvider("openai:gpt-6.2-sol", rail), "chat_gpt");
  assert.equal(initialPickerProvider("openai/gpt-6.3-astra", rail), "open_router");

  // Default is OpenRouter, so ChatGPT tab lists only ChatGPT models without Default or redundant heading.
  const cgRows = chatModelRows(all, sampleModels[0], "", "chat_gpt");
  assert.equal(cgRows.rows.length, 1);
  assert.equal(cgRows.rows[0].kind, "listed");
  assert.equal(chatModelHeading(cgRows.rows, 0, "", "chat_gpt"), null);

  // OpenRouter tab lists Default + OpenRouter models only.
  const orRows = chatModelRows(all, sampleModels[0], "", "open_router");
  assert.equal(orRows.rows[0].kind, "default");
  assert.equal(orRows.rows.some(row => row.kind === "listed" && row.model.id === "openai:gpt-6.2-sol"), false);

  // Typed model only appears in the matching provider tab.
  assert.equal(chatModelRows(all, sampleModels[0], "openai:gpt-7", "chat_gpt").rows.length, 1);
  assert.equal(chatModelRows(all, sampleModels[0], "openai:gpt-7", "open_router").rows.length, 0);
});
