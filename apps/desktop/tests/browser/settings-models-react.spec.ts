import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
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
  await openDesktop(page, { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, owner_model_choices: choices, set_owner_model: { ...owner, chat: setting("openai/gpt-6.3-astra", true) } });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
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

test("each job lists what it does and picks its own model, following another's until then", async ({ page }) => {
  const flash = "deepseek/deepseek-v4.1-flash-1214";
  const job = (name: string, follows: string | null, model = flash, picked = false, thinking: string | null = null) => ({ job: name, follows, setting: { model, default: flash, picked, thinking, default_thinking: "low" } });
  const jobs = [
    job("chat", null), job("sub_agents", "chat"), job("routines", "chat"), job("voice", null, "xiaomi/mimo-v2.6-flash", true),
    job("background", null), job("skill_reviewer", "background"), job("improvement_reviewer", "background"), job("event_triage", "background"), job("helpers", "chat"),
  ];
  const perJob = { ...owner, background: setting(flash, false), jobs };
  const picked = { ...perJob, jobs: jobs.map(entry => entry.job === "sub_agents" ? job("sub_agents", "chat", "anthropic/claude-haiku-5.5", true) : entry) };
  await openDesktop(page, { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: perJob, owner_model_choices: choices, set_owner_model: picked });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();

  const rows = sheet.locator(".djobs > .djob .djob-k");
  await expect(rows).toHaveText(["Chat", "Sub-agents", "Routines", "Live voice", "Memory keeper", "Skill reviewer", "Improvement reviewer", "Event triage", "Small helpers"]);
  const agents = sheet.locator("#model-sub_agents");
  await expect(agents).toHaveAccessibleName("Sub-agents: Same as Chat (DeepSeek: V4.1 Flash)");
  await expect(sheet.locator("#model-event_triage")).toHaveAccessibleName("Event triage: Same as Memory keeper (DeepSeek: V4.1 Flash)");
  // A clear name needs no text under it; an unclear one gets a few words.
  await expect(sheet.getByRole("group", { name: "Sub-agents" }).locator(".djob-text")).toHaveText("Sub-agents");
  await expect(sheet.getByRole("group", { name: "Small helpers" }).locator(".djob-about")).toHaveText("Titles, suggestions, summaries");
  if (shots) await sheet.screenshot({ path: `${shots}/models-jobs.png` });

  await agents.click();
  await expect(sheet.getByRole("option", { selected: true })).toHaveText(/Same as Chat/);
  // The list sits inside the window, wide enough for full names.
  const panel = await sheet.locator(".dcombo-panel").boundingBox();
  const view = page.viewportSize();
  expect(panel && view && panel.x >= 0 && panel.x + panel.width <= view.width && panel.y + panel.height <= view.height).toBe(true);
  expect(panel?.width ?? 0).toBeGreaterThanOrEqual(400);
  await expect(sheet.getByRole("option", { name: /Claude Haiku 5.5/ }).locator(".dcombo-name b")).toBeVisible();
  await sheet.getByRole("combobox", { name: "Search models for Sub-agents" }).fill("haiku");
  await sheet.getByRole("option", { name: /Claude Haiku 5.5/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_owner_model").map(call => call.args))).toEqual([{ kind: "sub_agents", model: "anthropic/claude-haiku-5.5" }]);
  await expect(agents).toHaveText(/Anthropic: Claude Haiku 5.5/);
  await expect(sheet.locator("#model-chat")).toHaveText(/DeepSeek: V4.1 Flash/);

  // Thinking: the job's default first, then the levels its model supports.
  const thinking = sheet.locator("#thinking-helpers");
  await expect(thinking).toHaveAccessibleName("Thinking: Low (default)");
  const thought = { ...picked, jobs: picked.jobs.map(entry => entry.job === "helpers" ? job("helpers", "chat", flash, false, "high") : entry) };
  await page.evaluate(value => window.__navigation.respond("set_job_thinking", value), thought);
  await thinking.click();
  await expect(page.getByRole("menuitemradio")).toHaveText([/Same as defaultLow, as Chat thinks/, /Off/, /Low/, /Medium/, /High/]);
  if (shots) await page.screenshot({ path: `${shots}/models-jobs-thinking.png` });
  await page.getByRole("menuitemradio", { name: /High/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_job_thinking").map(call => call.args))).toEqual([{ kind: "helpers", thinking: "high" }]);
  await expect(thinking).toHaveAccessibleName("Thinking: High");
  await expect(sheet).toBeVisible();
  // Live voice runs on a model that cannot think: Off is its only level.
  await sheet.locator("#thinking-voice").click();
  await expect(page.getByRole("menuitemradio")).toHaveText([/Same as default/, /Off/]);
  await page.keyboard.press("Escape");
  await expect(sheet).toBeVisible();
  if (shots) await sheet.screenshot({ path: `${shots}/models-jobs-picked.png` });
});

test("Auto-compact turns off and picks when, with what it gives on the chat model", async ({ page }) => {
  const on = { enabled: true, percent: 80, cap_tokens: 250_000 };
  await openDesktop(page, { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, owner_model_choices: choices, compaction_settings: on, set_compaction_settings: { ...on, percent: 50 } });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();
  const note = sheet.locator("#compactNote");
  await expect(note).toHaveText("Chats on DeepSeek: V4.1 Flash (164K window) compact at 131K tokens: 80% of the model's window, at most 250K tokens.");
  await expect(sheet.locator("#compact-percent-80")).toHaveAttribute("aria-checked", "true");
  if (shots) await sheet.screenshot({ path: `${shots}/models-compact.png` });

  const sent = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_compaction_settings").map(call => call.args));
  await sheet.locator("#compact-percent-50").click();
  await expect.poll(sent).toEqual([{ settings: { ...on, percent: 50 } }]);
  await expect(note).toHaveText(/compact at 82K tokens: 50%/);

  await page.evaluate(value => window.__navigation.respond("set_compaction_settings", value), { ...on, percent: 50, enabled: false });
  await sheet.getByRole("switch", { name: "Auto-compact" }).click();
  await expect.poll(sent).toHaveLength(2);
  await expect(note).toHaveText("Off: a chat is summarized only when it no longer fits the model's window.");
  await expect(sheet.locator("#compact-percent-50")).toHaveCount(0);
});

const gemini = { id: "google/gemini-embedding-2", label: "Gemini Embedding 2", dimensions: 3072, usd_per_million: 0.2, direct: false };
const small = { id: "openai/text-embedding-3-small", label: "OpenAI text-embedding-3-small", dimensions: 1536, usd_per_million: 0.02, direct: false };
const embedding = (moving: { to: string; done: number; total: number; error: string | null } | null, current = gemini.id, picked: string | null = null) =>
  ({ models: [gemini, small], default: gemini.id, picked, current, moving });

test("switching the memory search model greys its picker out, shows the move and opens it again when done", async ({ page }) => {
  await openDesktop(page, { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, owner_model_choices: choices,
    embedding_settings: embedding(null), set_embedding_model: embedding({ to: small.id, done: 0, total: 3800, error: null }, gemini.id, small.id) });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();
  const tile = sheet.getByRole("group", { name: "Memory search", exact: true });
  const picker = tile.locator("#embedding-model");
  await expect(picker).toHaveAccessibleName("Memory search: Gemini Embedding 2");
  await expect(picker.locator(".dvendor svg")).toBeVisible();
  await expect(picker).toBeEnabled();
  if (shots) await sheet.screenshot({ path: `${shots}/models-embedding.png` });

  await page.evaluate(value => window.__navigation.respond("embedding_settings", value), embedding({ to: small.id, done: 1240, total: 3800, error: null }, gemini.id, small.id));
  await picker.click();
  await expect(sheet.getByRole("option", { selected: true })).toHaveText("Gemini Embedding 2Server default$0.20 per 1M tokens3,072 dimensions");
  if (shots) await page.screenshot({ path: `${shots}/models-embedding-open.png` });
  await sheet.getByRole("option", { name: /text-embedding-3-small/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_embedding_model").map(call => call.args))).toEqual([{ model: small.id }]);
  const status = sheet.locator("#embeddingMove");
  await expect(status).toHaveText("Moving 0 of 3,800 memories to OpenAI text-embedding-3-small…");
  await expect(picker).toHaveAccessibleName("Memory search: OpenAI text-embedding-3-small");
  await expect(picker).toBeDisabled();
  await expect(status).toHaveText("Moving 1,240 of 3,800 memories to OpenAI text-embedding-3-small…");
  if (shots) await sheet.screenshot({ path: `${shots}/models-embedding-moving.png` });

  await page.evaluate(value => window.__navigation.respond("embedding_settings", value), embedding(null, small.id, small.id));
  await expect(status).toHaveCount(0);
  await expect(picker).toBeEnabled();
  await expect(picker).toHaveAccessibleName("Memory search: OpenAI text-embedding-3-small");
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
  };
  const disconnectedAuth = { ...providerAuth, needs_setup: true, openrouter_connected: false, openrouter_source: "none", embeddings_enabled: false };
  const serverKeys = {
    can_change: true,
    keys: [
      { service: "firecrawl", configured: true, source: "config" },
      { service: "eleven_labs", configured: false, source: "none" },
      { service: "mistral", configured: false, source: "none" },
      { service: "open_ai", configured: false, source: "none" },
    ],
  };
  const savedKeys = {
    can_change: true,
    keys: [
      { service: "firecrawl", configured: true, source: "config" },
      { service: "eleven_labs", configured: true, source: "saved" },
      { service: "mistral", configured: false, source: "none" },
      { service: "open_ai", configured: false, source: "none" },
    ],
  };
  await openDesktop(page, {
    status: linked,
    settings,
    list_devices: { devices: [], server: "answered" },
    owner_models: owner,
    owner_model_choices: choices,
    provider_auth: providerAuth,
    disconnect_provider_auth: disconnectedAuth,
    server_keys: serverKeys,
    set_server_key: savedKeys,
  });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();
  for (const [name, logo] of [["ChatGPT plan", "openai"], ["OpenRouter", "openrouter"], ["Firecrawl", "firecrawl"], ["Google AI", "gemini"]] as const) {
    await expect(sheet.getByRole("group", { name, exact: true }).locator(".dvendor svg")).toBeVisible();
    await expect(sheet.getByRole("group", { name, exact: true }).locator(".dvendor")).toHaveAttribute("data-logo", logo);
  }


  // OpenRouter from config.toml now shows a Disconnect button.
  const orRow = sheet.locator(".dprovider", { hasText: "OpenRouter" });
  await expect(orRow).toContainText("Connected via server config");
  await orRow.getByRole("button", { name: "Disconnect" }).click();
  await expect.poll(() => page.evaluate(() =>
    window.__navigation.calls().filter(c => c.command === "disconnect_provider_auth").map(c => c.args),
  )).toEqual([{ provider: "open_router" }]);
  await expect(orRow.getByRole("button", { name: "Connect with OpenRouter" })).toBeVisible();

  // Service API keys section lets the owner add ElevenLabs key live.
  const elRow = sheet.locator(".dprovider", { hasText: "ElevenLabs" });
  await elRow.getByRole("button", { name: "Add key" }).click();
  await elRow.getByLabel("ElevenLabs API key").fill("xi-secret-test");
  await elRow.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => page.evaluate(() =>
    window.__navigation.calls().filter(c => c.command === "set_server_key").map(c => c.args),
  )).toEqual([{ service: "eleven_labs", apiKey: "xi-secret-test" }]);
  await expect(elRow).toContainText("Saved on server");
});

for (const [server, media] of [["a server that makes media", ["fal", "venice", "zai", "meshy"]], ["an older server", []]] as const) test(`${server} lists the keys it takes`, async ({ page }) => {
  const keys = ["firecrawl", ...media].map(service => ({ service, configured: false, source: "none", last4: null }));
  await openDesktop(page, { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, server_keys: { can_change: true, keys } });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: /^Models/ }).click();
  await expect(page.getByText("Service API keys")).toBeVisible();
  for (const name of ["Venice", "Z.ai", "Meshy"]) await expect(page.getByText(name, { exact: true })).toHaveCount(media.length ? 1 : 0);
});

test("the owner keeps chat off OpenRouter only with ChatGPT connected, and adds a Google AI key", async ({ page }) => {
  const auth = {
    can_change: true, needs_setup: false, chatgpt_connected: false, chatgpt_email: null, chatgpt_plan: null,
    chatgpt_usage_url: "https://chatgpt.com/settings/usage", openrouter_connected: true, openrouter_source: "oauth",
    embeddings_enabled: true, openrouter_chat: true,
  };
  const google = (configured: boolean) => ({ can_change: true, keys: [{ service: "google", configured, source: configured ? "saved" : "none", last4: configured ? "1234" : null }] });
  await openDesktop(page, {
    status: linked, settings, list_devices: { devices: [], server: "answered" },
    owner_models: owner, owner_model_choices: choices,
    provider_auth: auth, connect_provider_auth: { ...auth, chatgpt_connected: true },
    set_openrouter_chat: { ...auth, chatgpt_connected: true, openrouter_chat: false },
    server_keys: google(false), set_server_key: google(true),
  });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();

  const chat = sheet.getByRole("switch", { name: "Use OpenRouter for chat" });
  await expect(chat).toBeChecked();
  await expect(chat).toBeDisabled();
  await sheet.getByRole("button", { name: "Continue with ChatGPT" }).click();
  await expect(chat).toBeEnabled();
  await chat.click();
  await expect(chat).not.toBeChecked();

  if (shots) await sheet.screenshot({ path: `${shots}/openrouter-chat.png` });
  const row = sheet.getByRole("group", { name: "Google AI", exact: true });
  await row.getByRole("button", { name: "Add key" }).click();
  await expect(row.getByRole("listitem")).toHaveCount(3);
  await row.getByRole("button", { name: "Open Google AI Studio" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "open_url").map(c => c.args))).toEqual([{ url: "https://aistudio.google.com/apikey" }]);
  if (shots) await row.screenshot({ path: `${shots}/google-key-steps.png` });
  await row.getByLabel("Google AI API key").fill("gemini-test-key");
  await row.getByRole("button", { name: "Save" }).click();
  await expect(row).toContainText("Saved on server");
  if (shots) await sheet.screenshot({ path: `${shots}/models-google-key.png` });

  const sent = await page.evaluate(() => window.__navigation.calls().filter(c => c.command === "set_openrouter_chat" || c.command === "set_server_key").map(c => c.args));
  expect(sent).toEqual([{ allowed: false }, { service: "google", apiKey: "gemini-test-key" }]);
});

test("a user who does not own the server adds and removes their own Firecrawl key", async ({ page }) => {
  const none = { user_key: false, server_key: true, last4: null };
  await openDesktop(page, {
    status: linked,
    settings,
    list_devices: { devices: [], server: "answered" },
    owner_models: { ...owner, can_change: false },
    owner_model_choices: choices,
    server_keys: { can_change: false, keys: [{ service: "firecrawl", configured: true, source: "saved", last4: null }] },
    firecrawl_integration: none,
    set_firecrawl_integration: { user_key: true, server_key: true, last4: "9z1a" },
  });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();

  const row = sheet.locator(".dprovider", { has: page.locator("[id^=own-firecrawl]") });
  await expect(row).toContainText("Using the server's key");
  await row.getByRole("button", { name: "Add key" }).click();
  await row.getByLabel("Your Firecrawl API key").fill(" fc-mine-9z1a ");
  await row.getByRole("button", { name: "Save" }).click();
  await expect(row).toContainText("Your key ••••9z1a");

  await page.evaluate(value => window.__navigation.respond("set_firecrawl_integration", value), none);
  await row.getByRole("button", { name: "Disconnect" }).click();
  await expect(row).toContainText("Using the server's key");
  expect(await page.evaluate(() =>
    window.__navigation.calls().filter(c => c.command === "set_firecrawl_integration").map(c => c.args),
  )).toEqual([{ apiKey: "fc-mine-9z1a" }, { apiKey: null }]);
});
