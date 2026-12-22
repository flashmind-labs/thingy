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
  await expect(sheet.getByRole("group", { name: "Sub-agents" })).toContainText("Agents a chat starts to work on parts of a task");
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

test("job rows line up their pickers and Test buttons whatever their labels", async ({ page }) => {
  const flash = "deepseek/deepseek-v4.1-flash-1214";
  const job = (name: string, follows: string | null, thinking: string | null, default_thinking: string) => ({ job: name, follows, setting: { model: flash, default: flash, picked: false, thinking, default_thinking } });
  const jobs = [
    job("chat", null, null, "medium"), job("sub_agents", "chat", "high", "low"), job("routines", "chat", null, "low"), job("voice", null, "off", "low"),
    job("background", null, null, "medium"), job("skill_reviewer", "background", "high", "low"), job("improvement_reviewer", "background", null, "low"), job("event_triage", "background", "low", "medium"), job("helpers", "chat", null, "low"),
  ];
  await openDesktop(page, { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: { ...owner, background: setting(flash, false), jobs }, owner_model_choices: choices });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();
  await expect(sheet.locator("#thinking-chat")).toHaveAccessibleName("Thinking: Medium (default)");
  await expect(sheet.locator("#thinking-sub_agents")).toHaveAccessibleName("Thinking: High");

  // Every row's model picker, thinking picker and Test button start at the same x.
  await expect(sheet.locator(".djobs .dthinkpick")).toHaveCount(9);
  const lefts = (selector: string) => sheet.locator(selector).evaluateAll(nodes => nodes.map(node => Math.round(node.getBoundingClientRect().left)));
  for (const selector of [".djobs .dcombo-field", ".djobs .dthinkpick", ".djobs .djob > .dbtn"]) {
    const xs = await lefts(selector);
    expect(xs, selector).toHaveLength(9);
    expect(new Set(xs).size, `${selector} at ${xs.join(", ")}`).toBe(1);
  }
  if (shots) await sheet.screenshot({ path: `${shots}/models-jobs-aligned.png` });
});

test("Test tries the running model and says how soon it answered", async ({ page }) => {
  await openDesktop(page, { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, owner_model_choices: choices, test_owner_model: { ok: true, first_token_ms: 412, total_ms: 655, error: null } });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();
  await sheet.locator("#model-voice-test").click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "test_owner_model").map(call => call.args))).toEqual([{ model: "xiaomi/mimo-v2.6-flash", kind: "voice" }]);
  await expect(sheet.getByText("Works: answered in 0.66 s, first words after 0.41 s.")).toBeVisible();
  if (shots) await sheet.screenshot({ path: `${shots}/models-tested.png` });
});

test("Decisions row picks from decision models without a thinking menu and tests via kind=decisions", async ({ page }) => {
  const decisionChoices = [
    model("google/gemini-decision-2", "Google: Gemini Decision 2", 0.1, 0, 262_144, true),
    model("subquadratic/subq-snap-1.3", "Subquadratic: SubQ Snap 1.3", 0.02, 0, 393_216, true),
  ];
  const withDecisions = {
    ...owner,
    jobs: [
      { job: "chat", follows: null, setting: { model: "deepseek/deepseek-v4.1-flash-1214", default: "deepseek/deepseek-v4.1-flash-1214", picked: false, thinking: null, default_thinking: "low" } },
      { job: "decisions", follows: null, setting: { model: "google/gemini-decision-2", default: "google/gemini-decision-2", picked: false, thinking: null, default_thinking: null } },
    ],
  };
  const updated = {
    ...withDecisions,
    jobs: [
      withDecisions.jobs[0],
      { job: "decisions", follows: null, setting: { model: "subquadratic/subq-snap-1.3", default: "google/gemini-decision-2", picked: true, thinking: null, default_thinking: null } },
    ],
  };
  await openDesktop(page, {
    status: linked,
    settings,
    list_devices: { devices: [], server: "answered" },
    owner_models: withDecisions,
    owner_model_choices: { ...choices, decision_models: decisionChoices },
    set_owner_model: updated,
    test_owner_model: { ok: true, first_token_ms: 120, total_ms: 140, error: null },
  });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();

  const row = sheet.getByRole("group", { name: "Decisions" });
  await expect(row).toBeVisible();
  await expect(sheet.locator("#thinking-decisions")).toHaveCount(0);
  const picker = sheet.locator("#model-decisions");
  await expect(picker).toHaveText("Google: Gemini Decision 2");

  await picker.click();
  await sheet.getByRole("option", { name: /SubQ Snap 1.3/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_owner_model").map(call => call.args))).toEqual([{ kind: "decisions", model: "subquadratic/subq-snap-1.3" }]);
  await expect(picker).toHaveText("Subquadratic: SubQ Snap 1.3");

  await sheet.locator("#model-decisions-test").click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "test_owner_model").map(call => call.args))).toEqual([{ model: "subquadratic/subq-snap-1.3", kind: "decisions" }]);
});

test("a refused pick says why under its slot", async ({ page }) => {
  await openDesktop(page, { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, owner_model_choices: choices });
  await page.evaluate(() => window.__navigation.rejectWith("set_owner_model", "glm-5.3-flashx does not work here: no endpoint matches the privacy settings: it needs a provider that keeps no data and does not train on it."));
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();
  await sheet.locator("#model-chat").click();
  await sheet.getByRole("combobox").fill("glm");
  await sheet.getByRole("option", { name: /GLM 5.3 FlashX/ }).click();
  await expect(sheet.getByRole("alert")).toHaveText(/no endpoint matches the privacy settings/);
  if (shots) await sheet.screenshot({ path: `${shots}/models-refused.png` });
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

test("Auto-compact takes a typed value, lights a matching chip and refuses one out of range", async ({ page }) => {
  const on = { enabled: true, percent: 80, cap_tokens: 250_000 };
  await openDesktop(page, { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, owner_model_choices: choices, compaction_settings: on, set_compaction_settings: { ...on, percent: 70 } });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();
  const note = sheet.locator("#compactNote");
  const sent = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_compaction_settings").map(call => call.args));

  const percent = sheet.locator("#compact-percent-custom");
  await expect(percent).toHaveValue("");
  await expect(percent).toHaveAttribute("placeholder", "Custom, e.g. 70%");
  await percent.fill("70");
  await expect(sheet.locator("#compact-percent-80")).toHaveAttribute("aria-checked", "false");
  await percent.press("Enter");
  await expect.poll(sent).toEqual([{ settings: { ...on, percent: 70 } }]);
  await expect(note).toHaveText("Chats on DeepSeek: V4.1 Flash (164K window) compact at 115K tokens: 70% of the model's window, at most 250K tokens.");
  await expect(percent).toHaveValue("70%");

  const cap = sheet.locator("#compact-cap-custom");
  await cap.fill("500k");
  await expect(sheet.locator("#compact-cap-500000")).toHaveAttribute("aria-checked", "true");

  await cap.fill("5k");
  await cap.press("Enter");
  await expect(sheet.getByRole("alert")).toHaveText("5K tokens is out of range: pick 8K to 10M.");
  await expect(cap).toHaveAttribute("aria-invalid", "true");
  await expect.poll(sent).toHaveLength(1);

  await page.evaluate(value => window.__navigation.respond("set_compaction_settings", value), { ...on, percent: 70, cap_tokens: 90_000 });
  await cap.fill("90k");
  await cap.blur();
  await expect.poll(sent).toHaveLength(2);
  await expect(note).toHaveText(/compact at 90K tokens: 70% of the model's window, at most 90K tokens\./);
  await expect(cap).toHaveValue("90K");
});

const gemini = { id: "google/gemini-embedding-2", label: "Gemini Embedding 2", dimensions: 3072, usd_per_million: 0.2 };
const small = { id: "openai/text-embedding-3-small", label: "OpenAI text-embedding-3-small", dimensions: 1536, usd_per_million: 0.02 };
const embedding = (moving: { to: string; done: number; total: number; error: string | null } | null, current = gemini.id, picked: string | null = null) =>
  ({ models: [gemini, small], default: gemini.id, picked, current, moving });

test("switching the memory search model greys its picker out, shows the move and opens it again when done", async ({ page }) => {
  await openDesktop(page, { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, owner_model_choices: choices,
    embedding_settings: embedding(null), set_embedding_model: embedding({ to: small.id, done: 0, total: 3800, error: null }, gemini.id, small.id) });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();
  const tile = sheet.getByRole("group", { name: "Memory search", exact: true });
  const picker = tile.getByRole("combobox", { name: "Memory search model" });
  await expect(picker).toHaveValue(gemini.id);
  await expect(tile).toContainText("$0.20 per 1M tokens · 3,072 dimensions");
  await expect(picker).toBeEnabled();
  if (shots) await sheet.screenshot({ path: `${shots}/models-embedding.png` });

  await page.evaluate(value => window.__navigation.respond("embedding_settings", value), embedding({ to: small.id, done: 1240, total: 3800, error: null }, gemini.id, small.id));
  await picker.selectOption(small.id);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_embedding_model").map(call => call.args))).toEqual([{ model: small.id }]);
  const status = sheet.locator("#embeddingMove");
  await expect(status).toHaveText("Moving 0 of 3,800 memories to OpenAI text-embedding-3-small…");
  await expect(picker).toHaveValue(small.id);
  await expect(picker).toBeDisabled();
  await expect(status).toHaveText("Moving 1,240 of 3,800 memories to OpenAI text-embedding-3-small…");
  if (shots) await sheet.screenshot({ path: `${shots}/models-embedding-moving.png` });

  await page.evaluate(value => window.__navigation.respond("embedding_settings", value), embedding(null, small.id, small.id));
  await expect(status).toHaveCount(0);
  await expect(picker).toBeEnabled();
  await expect(picker).toHaveValue(small.id);
});

test("a stopped move says why and offers Retry or switching back", async ({ page }) => {
  const failed = embedding({ to: small.id, done: 16, total: 40, error: "404: no endpoint for this model" }, gemini.id, small.id);
  await openDesktop(page, { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, owner_model_choices: choices,
    embedding_settings: failed, retry_embedding_move: failed, set_embedding_model: embedding(null) });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();
  await expect(sheet.locator("#embeddingMove")).toHaveText("Moving 16 of 40 memories to OpenAI text-embedding-3-small stopped. 404: no endpoint for this model");
  await expect(sheet.getByRole("combobox", { name: "Memory search model" })).toBeEnabled();
  if (shots) await sheet.screenshot({ path: `${shots}/models-embedding-failed.png` });

  const calls = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "retry_embedding_move" || call.command === "set_embedding_model").map(call => [call.command, call.args]));
  await sheet.getByRole("button", { name: "Retry" }).click();
  await expect.poll(calls).toEqual([["retry_embedding_move", {}]]);
  await sheet.getByRole("button", { name: "Switch back to Gemini Embedding 2" }).click();
  await expect.poll(calls).toEqual([["retry_embedding_move", {}], ["set_embedding_model", { model: null }]]);
  await expect(sheet.locator("#embeddingMove")).toHaveCount(0);
  await expect(sheet.getByRole("combobox", { name: "Memory search model" })).toHaveValue(gemini.id);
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
