import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const job = { model: "vendor/chat", default: "vendor/chat", picked: false, thinking: null, default_thinking: null };
const owner = { can_change: true, chat: job, voice: job, suggested: [], jobs: [] };
const day = (text: string) => Date.parse(text) / 1000;
const model = (id: string, name: string, more: object = {}) =>
  ({ id, name, live: false, suggested: false, languages: null, more_languages: false, released: null, voices: [], blocked: null, ...more });
const scribe = "ElevenLabs: Scribe v3";
const voiceModels = {
  can_change: true,
  input: { model: "elevenlabs/scribe-v3", name: scribe, default_name: scribe, picked: false, voice: null },
  speech: { model: "elevenlabs/eleven-v4-turbo", name: "ElevenLabs: Eleven v4 Turbo", default_name: "ElevenLabs: Eleven v4 Turbo", picked: false, voice: "george" },
  input_choices: [
    model("live:elevenlabs", "ElevenLabs: Scribe v3 Live", { live: true, suggested: true, languages: 90, more_languages: true, released: day("2026-11-10"), blocked: "key" }),
    model("elevenlabs/scribe-v3", scribe, { suggested: true, languages: 90, more_languages: true, released: day("2026-11-10") }),
    model("microsoft/mai-transcribe-2.5", "Microsoft AI: MAI-Transcribe 2.5", { suggested: true, languages: 60, released: day("2026-12-03") }),
    model("openai/gpt-transcribe", "OpenAI: GPT Transcribe", { released: day("2026-08-05"), blocked: "privacy" }),
    model("openai/whisper-large-v3", "OpenAI: Whisper Large V3", { languages: 99, more_languages: true, released: day("2023-11-06") }),
  ],
  speech_choices: [
    model("elevenlabs/eleven-v4-turbo", "ElevenLabs: Eleven v4 Turbo", { suggested: true, released: day("2026-10-07"), voices: ["george", "sarah"] }),
    model("mistralai/voxtral-mini-tts-3-1", "Mistral: Voxtral Mini TTS 3.1", { suggested: true, released: day("2026-12-21"), voices: ["en_paul_neutral", "gb_jane_sarcasm"] }),
  ],
};
const shots = process.env.MODELS_SCREENS;
const base = { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, owner_model_choices: { models: [] } };

test("voice input lists every model with its languages, sorts them and picks one", async ({ page }) => {
  const picked = { ...voiceModels, input: { ...voiceModels.input, model: "openai/whisper-large-v3", name: "OpenAI: Whisper Large V3", picked: true } };
  await openDesktop(page, { ...base, voice_models: voiceModels, set_voice_model: picked });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Voice/ }).click();
  const field = sheet.locator("#voice-model-input");
  await expect(field).toHaveAccessibleName(`Voice input: Server default (${scribe})`);
  await field.click();
  const options = sheet.getByRole("option");
  await expect(options).toHaveCount(6);
  await expect(options.filter({ hasText: "MAI-Transcribe" })).toContainText("60 languagesDec 2026");
  const barred = options.filter({ hasText: "GPT Transcribe" });
  await expect(barred).toHaveAttribute("aria-disabled", "true");
  await expect(barred).toContainText("Blocked by your OpenRouter privacy settings");
  if (shots) await page.screenshot({ path: `${shots}/voice-input.png` });

  await barred.click({ force: true });
  await expect(options).toHaveCount(6);
  await sheet.getByRole("radio", { name: "Newest" }).click();
  await expect(options.nth(1)).toContainText("MAI-Transcribe 2.5");
  await sheet.getByRole("radio", { name: "Most languages" }).click();
  await expect(options.nth(1)).toContainText("Whisper Large V3");
  if (shots) await page.screenshot({ path: `${shots}/voice-input-languages.png` });
  await expect(sheet.getByRole("combobox")).toBeFocused();
  await options.nth(1).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_voice_model").map(call => call.args)))
    .toEqual([{ job: "input", model: "openai/whisper-large-v3", voice: null }]);
  await expect(field).toHaveText("OpenAI: Whisper Large V3");
});

test("the spoken voice picks a voice and plays it", async ({ page }) => {
  const speech = { ...voiceModels.speech, model: "mistralai/voxtral-mini-tts-3-1", name: "Mistral: Voxtral Mini TTS 3.1", picked: true, voice: "en_paul_neutral" };
  await openDesktop(page, { ...base, voice_models: { ...voiceModels, speech }, set_voice_model: { ...voiceModels, speech: { ...speech, voice: "gb_jane_sarcasm" } }, voice_sample: [73, 68, 51] });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Voice/ }).click();
  const voice = sheet.locator("#speech-voice");
  await expect(voice).toHaveAccessibleName("Voice: En paul neutral");
  await sheet.locator("#voice-model-speech").scrollIntoViewIfNeeded();
  if (shots) await sheet.screenshot({ path: `${shots}/voice-rows.png` });
  await voice.click();
  if (shots) await page.screenshot({ path: `${shots}/voice-speaker-open.png` });
  await sheet.getByRole("option", { name: "Gb jane sarcasm" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_voice_model").map(call => call.args)))
    .toEqual([{ job: "speech", model: "mistralai/voxtral-mini-tts-3-1", voice: "gb_jane_sarcasm" }]);
  await expect(voice).toHaveAccessibleName("Voice: Gb jane sarcasm");
  await sheet.locator("#speech-play").click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "voice_sample").length)).toBe(1);
});

test("an older server shows no voice rows", async ({ page }) => {
  await openDesktop(page, { ...base, voice_models: null });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Voice/ }).click();
  await expect(sheet.getByRole("group", { name: "Notes" })).toBeVisible();
  await expect(sheet.locator("#voice-model-input")).toHaveCount(0);
});

test("a maker without a bundled logo shows the one from the server", async ({ page }) => {
  const choices = [model("madeup/one", "Made Up: One")];
  const maker_icon = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2" fill="#000"><path d="M0 0h2v2H0z"/></svg>';
  await openDesktop(page, { ...base, voice_models: { ...voiceModels, input_choices: choices }, maker_icon });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Voice/ }).click();
  await sheet.locator("#voice-model-input").click();
  await expect(sheet.getByRole("option", { name: /Made Up/ }).locator(".dvendor[data-logo=madeup] img")).toBeVisible();
});
