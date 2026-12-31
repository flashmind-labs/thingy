import { expect, test } from "@playwright/test";
import { PHONE, openDesktop, openSettings } from "./harness.ts";

const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const setting = (model: string, picked: boolean) => ({ model, default: "deepseek/deepseek-v4.1-flash-1214", picked, thinking: null, default_thinking: null });
const owner = { can_change: true, chat: setting("deepseek/deepseek-v4.1-flash-1214", false), voice: setting("xiaomi/mimo-v2.6-flash", true), suggested: ["deepseek/deepseek-v4.1-flash-1214", "xiaomi/mimo-v2.6-flash"], jobs: [] };
const model = (id: string, name: string, input: number, output: number, context: number, suggested = false) =>
  ({ id, name, context_length: context, input_price: input, output_price: output, images: false, audio: false, suggested, first_token_ms: suggested ? 400 : null, reasoning: !id.startsWith("xiaomi/") });
const choices = { models: [
  model("deepseek/deepseek-v4.1-flash-1214", "DeepSeek: V4.1 Flash", 0.14, 0.56, 163_840, true),
  model("xiaomi/mimo-v2.6-flash", "Xiaomi: MiMo V2.6 Flash", 0.1, 0.3, 262_144, true),
  model("anthropic/claude-haiku-5.5", "Anthropic: Claude Haiku 5.5", 1, 5, 200_000),
  model("google/gemini-3.8-flash", "Google: Gemini 3.8 Flash", 0.3, 2.5, 1_048_576),
  model("openai/gpt-6.3-astra", "OpenAI: GPT-6.3 Astra", 1.25, 10, 400_000),
  model("openai/gpt-6.3-astra-mini", "OpenAI: GPT-6.3 Astra Mini", 0.25, 2, 400_000),
  model("z-ai/glm-5.3-flashx", "Z.ai: GLM 5.3 FlashX", 0.05, 0.4, 131_072),
] };
const shots = process.env.MODELS_SCREENS;

test("a model slot is a searchable dropdown that picks with the keyboard", async ({ page }) => {
  await openDesktop(page, { settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, owner_model_choices: choices, set_owner_model: { ...owner, chat: setting("openai/gpt-6.3-astra", true) } });
  const sheet = await openSettings(page);
  await sheet.getByRole("button", { name: /^Models/ }).click();
  const chat = sheet.locator("#model-chat");
  await expect(chat).toHaveAccessibleName("Chat: Server default (DeepSeek: V4.1 Flash)");
  await expect(chat).toHaveText("DeepSeek: V4.1 Flash");
  await expect(sheet.locator("#model-voice")).toHaveText("Xiaomi: MiMo V2.6 Flash");
  await expect(sheet.getByRole("group", { name: "Chat", exact: true }).locator(".djob-via")).toHaveText("OpenRouter");
  if (shots) await sheet.screenshot({ path: `${shots}/models-page.png` });

  await chat.click();
  const search = sheet.getByRole("combobox", { name: "Search models for Chat" });
  await expect(search).toBeFocused();
  await expect(sheet.getByRole("option")).toHaveCount(8);
  await expect(sheet.getByRole("option", { selected: true })).toHaveText(/Server default/);
  await expect(sheet.getByRole("option", { name: /Claude Haiku/ }).locator(".dvendor[data-logo=claude] svg")).toHaveCount(1);
  await expect(sheet.getByRole("option", { name: /GLM 5.3/ }).locator(".dvendor[data-logo=zai] svg")).toHaveCount(1);
  if (shots) await page.screenshot({ path: `${shots}/models-open.png` });

  await search.fill("astra");
  await expect(sheet.getByRole("option")).toHaveCount(2);
  if (shots) await page.screenshot({ path: `${shots}/models-search.png` });
  await search.press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_owner_model").map(call => call.args))).toEqual([{ kind: "chat", model: "openai/gpt-6.3-astra" }]);
  await expect(search).toHaveCount(0);
  await expect(chat).toHaveText(/OpenAI: GPT-6.3 Astra/);

  await chat.click();
  await sheet.getByRole("combobox").fill("vendor/new-model");
  await expect(sheet.getByRole("option")).toHaveText([/Use vendor\/new-model/]);
  await expect(sheet.getByRole("option").locator(".dvendor:not([data-logo]) svg")).toHaveCount(1);
  if (shots) await page.screenshot({ path: `${shots}/models-typed.png` });
  await page.keyboard.press("Escape");
  await expect(sheet.getByRole("combobox")).toHaveCount(0);
  await expect(chat).toBeFocused();
  await expect(sheet).toBeVisible();
});

test("owner can disconnect config-managed OpenRouter and manage service API keys", async ({ page }) => {
  const providerAuth = {
    can_change: true,
    needs_setup: false,
    chatgpt_connected: false,
    chatgpt_email: null,
    chatgpt_plan: null,
    chatgpt_usage_url: "https://chatgpt.com/settings/usage",
    openrouter_connected: true,
    openrouter_source: "config",
    embeddings_enabled: true,
    openrouter_chat: true,
    openrouter_images: true,
    openrouter_video: true,
    direct_chat: [],
    direct_chat_off: [],
    images_off: [],
    video_off: [],
    grok_connected: false,
    grok_email: null,
  };
  const disconnectedAuth = { ...providerAuth, needs_setup: true, openrouter_connected: false, openrouter_source: "none", embeddings_enabled: false };
  const serverKeys = {
    can_change: true,
    keys: [
      { service: "firecrawl", configured: true, source: "config" },
      { service: "eleven_labs", configured: false, source: "none" },
      { service: "mistral", configured: false, source: "none" },
      { service: "open_ai", configured: false, source: "none" },
      { service: "venice", configured: false, source: "none" },
      { service: "kling", configured: false, source: "none" },
    ],
  };
  const savedKeys = {
    can_change: true,
    keys: [
      { service: "firecrawl", configured: true, source: "config" },
      { service: "eleven_labs", configured: true, source: "saved" },
      { service: "mistral", configured: false, source: "none" },
      { service: "open_ai", configured: false, source: "none" },
      { service: "venice", configured: false, source: "none" },
      { service: "kling", configured: false, source: "none" },
    ],
  };
  await openDesktop(page, {
    settings,
    list_devices: { devices: [], server: "answered" },
    owner_models: {
      ...owner,
      jobs: [
        { job: "chat", follows: null, setting: owner.chat },
        { job: "routines", follows: null, setting: owner.chat },
        { job: "event_triage", follows: null, setting: owner.chat },
      ],
    },
    owner_model_choices: choices,
    provider_auth: providerAuth,
    disconnect_provider_auth: disconnectedAuth,
    connect_provider_auth: { ...disconnectedAuth, grok_connected: true, grok_email: "sam@example.com" },
    set_direct_chat: { ...providerAuth, direct_chat_off: ["venice"] },
    set_provider_media: { ...providerAuth, direct_chat_off: ["venice"], images_off: ["venice"] },
    server_keys: serverKeys,
    firecrawl_integration: { user_key: true, server_key: true, last4: "test" },
    set_server_key: { ...serverKeys, keys: serverKeys.keys.map(key => key.service === "venice" ? { ...key, configured: true, source: "saved" } : key) },
  });
  const sheet = await openSettings(page);
  await sheet.getByRole("button", { name: /^Models/ }).click();
  await expect(sheet.getByRole("group", { name: "Chat", exact: true })).toBeVisible();
  await expect(sheet.getByRole("group", { name: "Event triage", exact: true })).toBeVisible();
  await expect(sheet.getByRole("group", { name: "Routines", exact: true })).toHaveCount(0);
  for (const [name, logo] of [["ChatGPT plan", "openai"], ["Grok subscription", "xai"], ["OpenRouter", "openrouter"], ["Firecrawl", "firecrawl"]] as const) {
    await expect(sheet.getByRole("group", { name, exact: true }).locator(".dvendor svg")).toBeVisible();
    await expect(sheet.getByRole("group", { name, exact: true }).locator(".dvendor")).toHaveAttribute("data-logo", logo);
  }

  // OpenRouter from config.toml now shows a Disconnect button.
  const orRow = sheet.locator(".dprovider", { hasText: "OpenRouter" });
  await expect(orRow).toContainText("Connected via server config");
  // Without ChatGPT nothing else could answer, so OpenRouter cannot be switched off.
  const openRouterSwitch = orRow.getByRole("switch", { name: "Allow OpenRouter for chat" });
  await expect(openRouterSwitch).toBeChecked();
  await expect(openRouterSwitch).toBeDisabled();
  await expect(orRow.getByRole("switch", { name: "Allow OpenRouter for images" })).toBeChecked();
  await expect(orRow.getByRole("switch", { name: "Allow OpenRouter for video" })).toBeChecked();
  await orRow.getByRole("button", { name: "Disconnect" }).click();
  await expect.poll(() => page.evaluate(() =>
    window.__navigation.calls().filter(c => c.command === "disconnect_provider_auth").map(c => c.args),
  )).toEqual([{ provider: "open_router" }]);
  await expect(orRow.getByRole("button", { name: "Connect with OpenRouter" })).toBeVisible();

  // A Grok subscription is connected like the ChatGPT plan.
  const grok = sheet.getByRole("group", { name: "Grok subscription", exact: true });
  await grok.getByRole("button", { name: "Continue with Grok" }).click();
  await expect(grok).toContainText("Using Grok subscription (sam@example.com)");

  // Venice sits with the model providers, on the key its pictures and videos use.
  const venice = sheet.getByRole("group", { name: "Venice", exact: true });
  await expect(venice).toContainText("Not configured");
  await venice.getByRole("button", { name: "Add key" }).click();
  await venice.getByLabel("Venice API key").fill("venice-secret-test");
  await venice.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => page.evaluate(() =>
    window.__navigation.calls().filter(c => c.command === "set_server_key").map(c => c.args),
  )).toEqual([{ service: "venice", apiKey: "venice-secret-test" }]);
  await expect(venice).toContainText("Saved on server");
  const veniceSwitch = venice.getByRole("switch", { name: "Allow Venice for chat" });
  await expect(veniceSwitch).toBeChecked();
  await veniceSwitch.click();
  await expect.poll(() => page.evaluate(() =>
    window.__navigation.calls().filter(c => c.command === "set_direct_chat").map(c => c.args),
  )).toEqual([{ service: "venice", allowed: false }]);
  await expect(veniceSwitch).not.toBeChecked();
  const veniceImagesSwitch = venice.getByRole("switch", { name: "Allow Venice for images" });
  const veniceVideoSwitch = venice.getByRole("switch", { name: "Allow Venice for video" });
  await expect(veniceImagesSwitch).toBeChecked();
  await expect(veniceVideoSwitch).toBeChecked();
  // The switch flips once the change is saved, however long the model lists take to read again.
  await page.evaluate(() => window.__navigation.hold("owner_model_choices"));
  await veniceImagesSwitch.click();
  await expect.poll(() => page.evaluate(() =>
    window.__navigation.calls().filter(c => c.command === "set_provider_media").map(c => c.args),
  )).toEqual([{ service: "venice", kind: "image", allowed: false }]);
  await expect(veniceImagesSwitch).not.toBeChecked();
  await expect(veniceVideoSwitch).toBeEnabled();
  await page.evaluate(() => window.__navigation.release("owner_model_choices"));
  await page.evaluate(keys => window.__navigation.respond("set_server_key", keys), savedKeys);

  await expect(sheet).toContainText("Your key ••••test");
  await expect(sheet).not.toContainText("Shared API keys");
  await sheet.getByRole("button", { name: "Thingy server", exact: true }).click();
  await expect(sheet).toContainText("Shared API keys");
  await expect(sheet).toContainText("Your chats use your personal key in Models");
  if (shots) {
    await sheet.getByRole("group", { name: "Firecrawl", exact: true }).scrollIntoViewIfNeeded();
    await page.screenshot({ path: `${shots}/shared-keys-desktop.png` });
  }
  for (const [name, logo] of [["Firecrawl", "firecrawl"], ["Google AI", "gemini"], ["Kling", "kling"]] as const) {
    await expect(sheet.getByRole("group", { name, exact: true }).locator(".dvendor svg")).toBeVisible();
    await expect(sheet.getByRole("group", { name, exact: true }).locator(".dvendor")).toHaveAttribute("data-logo", logo);
  }
  const elRow = sheet.locator(".dprovider", { hasText: "ElevenLabs" });
  await elRow.getByRole("button", { name: "Add key" }).click();
  await elRow.getByLabel("ElevenLabs API key").fill("xi-secret-test");
  await elRow.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => page.evaluate(() =>
    window.__navigation.calls().filter(c => c.command === "set_server_key").map(c => c.args),
  )).toContainEqual({ service: "eleven_labs", apiKey: "xi-secret-test" });
  await expect(elRow).toContainText("Saved on server");
});

test.describe("mobile", () => {
  test.use(PHONE);

  test("compact provider and service key rows align icons with card rows", async ({ page }) => {
    const providerAuth = {
      can_change: true,
      needs_setup: false,
      chatgpt_connected: true,
      chatgpt_email: "user@example.com",
      chatgpt_plan: "Plus",
      chatgpt_usage_url: "https://chatgpt.com/settings/usage",
      openrouter_connected: true,
      openrouter_source: "config",
      embeddings_enabled: true,
      openrouter_chat: false,
      direct_chat: ["mistral"],
      direct_chat_off: ["venice"],
    };
    const serverKeys = {
      can_change: true,
      keys: [
        { service: "firecrawl", configured: true, source: "saved", last4: "1111" },
        { service: "eleven_labs", configured: true, source: "saved", last4: "2222" },
        { service: "mistral", configured: false, source: "none" },
        { service: "open_ai", configured: false, source: "none" },
        { service: "google", configured: true, source: "saved", last4: "3333" },
        { service: "fal", configured: false, source: "none" },
        { service: "venice", configured: true, source: "saved", last4: "4444" },
        { service: "kling", configured: false, source: "none" },
        { service: "zai", configured: false, source: "none" },
      ],
    };
    await openDesktop(page, {
      settings,
      list_devices: { devices: [], server: "answered" },
      owner_models: owner,
      owner_model_choices: choices,
      provider_auth: providerAuth,
      server_keys: serverKeys,
    });
    await page.locator(".cc-menu-btn").click();
    const sheet = await openSettings(page);
    await sheet.getByRole("button", { name: /^Models/ }).click();
    await expect(sheet.getByRole("switch", { name: "Allow OpenRouter for chat" })).not.toBeChecked();
    await expect(sheet.getByRole("switch", { name: "Allow Venice for chat" })).not.toBeChecked();
    await expect(sheet.getByRole("switch", { name: "Allow Mistral for chat" })).toHaveCount(0);
    await sheet.getByRole("button", { name: "Back to Settings" }).click();
    await sheet.locator('[data-goto="devices"]').click();
    const firecrawlHead = sheet.getByRole("group", { name: "Firecrawl" }).locator(".dprovider-mhead");
    await expect(firecrawlHead).toBeVisible();
    expect((await firecrawlHead.boundingBox())?.height).toBeLessThanOrEqual(42);
    if (shots) {
      await firecrawlHead.scrollIntoViewIfNeeded();
      await page.screenshot({ path: `${shots}/shared-keys-phone.png` });
    }

    await sheet.getByRole("button", { name: "Back to Settings" }).click();
    await sheet.locator('.dset-mrow[data-goto="models"]').click();

    const chatgptHead = sheet.getByRole("group", { name: "ChatGPT plan" }).locator(".dprovider-mhead");
    const toggle = sheet.locator(".dprovider-m > .dtoggle").first();
    await expect(chatgptHead).toBeVisible();
    await expect(toggle).toBeVisible();

    const metrics = await page.evaluate(() => {
      const head = document.querySelector(".dprovider-mhead")!;
      const logo = head.querySelector(".dvendor")!;
      const name = head.querySelector(".dprovider-mname")!;
      const toggleText = document.querySelector(".dprovider-m > .dtoggle > span")!;
      const headBox = head.getBoundingClientRect();
      const logoBox = logo.getBoundingClientRect();
      const nameBox = name.getBoundingClientRect();
      const toggleBox = toggleText.getBoundingClientRect();
      return {
        rowHeight: headBox.height,
        iconToNameGap: nameBox.left - logoBox.right,
        iconLeftDeltaFromToggle: Math.abs(logoBox.left - toggleBox.left),
      };
    });
    expect(metrics.rowHeight).toBeLessThanOrEqual(42);
    expect(metrics.iconToNameGap).toBeLessThanOrEqual(9);
    expect(metrics.iconLeftDeltaFromToggle).toBeLessThanOrEqual(1);
    if (shots) await sheet.screenshot({ path: `${shots}/models-mobile.png` });
  });
});
