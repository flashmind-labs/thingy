import test from "node:test";
import assert from "node:assert/strict";
import { adoptModel, chooseModel, modelOverrideOf, NO_MODEL_PICKS, parseModelPicks, shortModelName } from "../src/chat/model-state.ts";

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

test("stored model picks parse safely and shortModelName strips vendor prefixes", () => {
  const picks = adoptModel(chooseModel(NO_MODEL_PICKS, null, "anthropic/claude-sonnet-5.6", null), "chat-1");
  assert.deepEqual(parseModelPicks(JSON.stringify(picks)), picks);
  assert.deepEqual(parseModelPicks(null), NO_MODEL_PICKS);
  assert.deepEqual(parseModelPicks("bad json"), NO_MODEL_PICKS);
  assert.equal(shortModelName("OpenAI: GPT-6.3 Astra"), "GPT-6.3 Astra");
  assert.equal(shortModelName("anthropic/claude-sonnet-5.6"), "claude-sonnet-5.6");
});
