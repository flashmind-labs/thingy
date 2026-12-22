import assert from "node:assert/strict";
import { test } from "node:test";
import { blockedReason, inputNote, languagesLabel, releasedLabel, speechVoices, voiceHeading, voiceName, voiceOptions, voiceSorts, type VoiceModelChoice, type VoiceModels, type VoiceOption } from "../src/settings/voice-models-state.ts";

const day = (text: string) => Date.parse(text) / 1000;
const model = (id: string, more: Partial<VoiceModelChoice> = {}): VoiceModelChoice =>
  ({ id, name: id, live: false, suggested: false, languages: null, more_languages: false, released: null, voices: [], blocked: null, ...more });
const live = model("live:elevenlabs", { name: "ElevenLabs: Scribe v3 Live", live: true, suggested: true, languages: 90, more_languages: true, released: day("2026-11-10") });
const small = model("vendor/small", { suggested: true, languages: 54, released: day("2026-12-21") });
const old = model("vendor/old", { languages: 98, released: day("2023-03-01") });
const quiet = model("vendor/quiet");
const barred = model("vendor/barred", { languages: 200, released: day("2026-12-30"), blocked: "privacy" });
const choices = [live, small, barred, old, quiet];
const setting = { model: "live:elevenlabs", name: live.name, default_name: live.name, picked: false, voice: null };
const ids = (options: VoiceOption[]) => options.map(option => option.kind === "default" ? "default" : option.model.id);

test("each order keeps the server's own first and what cannot be picked last", () => {
  const order = (sort: Parameters<typeof voiceOptions>[3]) => ids(voiceOptions(setting, choices, "", sort)).slice(1);
  assert.deepEqual(ids(voiceOptions(setting, choices, "", "recommended"))[0], "default");
  assert.deepEqual(order("recommended"), ["live:elevenlabs", "vendor/small", "vendor/old", "vendor/quiet", "vendor/barred"]);
  assert.deepEqual(order("newest"), ["vendor/small", "live:elevenlabs", "vendor/old", "vendor/quiet", "vendor/barred"]);
  assert.deepEqual(order("languages"), ["vendor/old", "live:elevenlabs", "vendor/small", "vendor/quiet", "vendor/barred"]);
  assert.deepEqual(order("name"), ["live:elevenlabs", "vendor/old", "vendor/quiet", "vendor/small", "vendor/barred"]);
});

test("a search keeps the models that hold every word", () => {
  assert.deepEqual(ids(voiceOptions(setting, choices, "vendor sm", "newest")), ["vendor/small"]);
  assert.deepEqual(ids(voiceOptions(setting, choices, "nothing", "newest")), []);
});

test("labels say what is known and nothing else", () => {
  assert.equal(languagesLabel(live), "90+ languages");
  assert.equal(languagesLabel(small), "54 languages");
  assert.equal(languagesLabel(quiet), "");
  assert.equal(releasedLabel(old), "Mar 2023");
  assert.equal(releasedLabel(quiet), "");
  assert.equal(blockedReason(small), null);
  assert.equal(blockedReason({ ...live, blocked: "key" }), "Connect OpenRouter or add an ElevenLabs key to use it");
  assert.match(blockedReason(barred) ?? "", /privacy settings/);
});

test("headings split the recommended, the rest and what cannot be picked", () => {
  const options = voiceOptions(setting, choices, "", "recommended");
  assert.deepEqual(options.map((_, index) => voiceHeading(options, index, "recommended")), [null, "Recommended", null, "All models", null, "Not available"]);
  const newest = voiceOptions(setting, choices, "", "newest");
  assert.deepEqual(newest.map((_, index) => voiceHeading(newest, index, "newest")), [null, "Models", null, null, null, "Not available"]);
});

test("languages are an order only where some model tells them", () => {
  assert.deepEqual(voiceSorts([quiet]).map(({ sort }) => sort), ["recommended", "newest", "name"]);
  assert.equal(voiceSorts(choices).length, 4);
});

test("the note and the voices follow the model in use", () => {
  const speech = { model: "vendor/speaks", name: "Speaks", default_name: "Other", picked: true, voice: "ann" };
  const models: VoiceModels = { can_change: true, input: setting, speech, input_choices: choices, speech_choices: [model("vendor/speaks", { voices: ["ann", "bob"] })] };
  assert.equal(inputNote(models), "Words show as you speak");
  assert.equal(inputNote({ ...models, input: { ...setting, model: "vendor/small" } }), "Words show each time you pause");
  assert.match(inputNote({ ...models, input: { ...setting, model: "" } }), /Connect OpenRouter/);
  assert.deepEqual(speechVoices(models), ["ann", "bob"]);
  assert.deepEqual(speechVoices({ ...models, speech: { ...speech, voice: "gone" } }), ["gone", "ann", "bob"]);
  assert.equal(voiceName("en_paul_neutral"), "En paul neutral");
  assert.equal(voiceName("en-US-Harper:MAI-Voice-2"), "En-US-Harper");
});
