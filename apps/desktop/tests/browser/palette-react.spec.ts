import { expect, test, type Page } from "@playwright/test";
import { SETTINGS } from "../../src/settings/settings-index.ts";
import { openDesktop } from "./harness.ts";

test("palette search keeps its field and selected result across index refreshes", async ({ page }) => {
  const routine = (id: string, title: string) => ({ kind: "routine", id, title, detail: "Daily", updated_at: null, keys: [title.toLowerCase()] });
  const index = { chats: [], memories: [], routines: [routine("one", "Example one"), routine("two", "Example two")] };
  await openDesktop(page, { center_palette_index: index, center_find_text: [] });
  await page.getByRole("button", { name: /^Search/ }).click();
  const dialog = page.getByRole("dialog", { name: "Search" }), input = dialog.getByRole("combobox");
  await input.fill("Example");
  const options = dialog.getByRole("option");
  await expect(options).toHaveCount(2);
  await page.keyboard.press("ArrowDown");
  await expect(options.nth(1)).toHaveAttribute("aria-selected", "true");
  await input.evaluate(element => { element.dataset.identity = "kept"; });
  await options.nth(1).evaluate(element => { element.dataset.identity = "kept"; });
  await page.evaluate(() => window.__navigation.emit("palette-changed", null));
  await expect(input).toHaveAttribute("data-identity", "kept");
  await expect(input).toBeFocused();
  await expect(options.nth(1)).toHaveAttribute("data-identity", "kept");
  await expect(options.nth(1)).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole("button", { name: /^Search/ })).toBeFocused();
});

test("palette search shows when each chat was last active", async ({ page }) => {
  const now = Date.now();
  const chat = (id: string, title: string, detail: string, updated_at: number) => ({ kind: "chat", id, title, detail, updated_at, keys: detail ? [] : [title.toLowerCase()] });
  const index = { chats: [chat("one", "Phone options", "", now - 5 * 60000)], memories: [], routines: [] };
  await openDesktop(page, { center_palette_index: index, center_find_text: [chat("two", "Family tree", "...a phone call with a long excerpt that has to be cut short to leave room for the time at the end of the row...", now - 12 * 60000)] });
  await page.getByRole("button", { name: /^Search/ }).click();
  const dialog = page.getByRole("dialog", { name: "Search" });
  await dialog.getByRole("combobox").fill("phone");
  const options = dialog.getByRole("option").filter({ has: page.locator(".w") });
  await expect(options).toHaveCount(2);
  await expect(options.nth(0).locator(".w")).toHaveText("5 min ago");
  await expect(options.nth(1).locator(".w")).toHaveText("12 min ago");
  await dialog.screenshot({ path: "test-results/palette-chat-time.png" });
});

test("rows of an earlier query go, and the top hit comes first", async ({ page }) => {
  const entry = (kind: string, id: string, title: string, updated_at: number | null = null) => ({ kind, id, title, detail: "", updated_at, archived: false, keys: [title.toLowerCase()] });
  const index = { chats: [entry("chat", "one", "GrapheneOS options", 1)], memories: [entry("memory", "m", "Uses graphene")], routines: [] };
  await openDesktop(page, { center_palette_index: index, center_find_text: [entry("chat", "two", "Boot layer", 2)] });
  await page.getByRole("button", { name: /^Search/ }).click();
  const dialog = page.getByRole("dialog", { name: "Search" }), options = dialog.getByRole("option");
  await dialog.getByRole("combobox").pressSequentially("graphene");
  await expect(options).toHaveCount(3);
  await expect(dialog.locator("h5")).toHaveText(["Top hit", "Chats", "Memories"]);
  await expect(options.first()).toContainText("GrapheneOS options");
  await expect(options.first()).toHaveAttribute("aria-selected", "true");
});

const at = Date.UTC(2026, 11, 3, 12);
const app = (slug: string, name: string, connected: boolean) => ({ slug, name, description: `${name} for you`, logo_url: null, connected, configured: true, kind: "composio" });
const skill = (id: string, name: string) => ({ id, name, description: "", body: "Do it", html: "<p>Do it</p>", enabled: true, uses: 0, last_used: null, updated_at: "2026-12-03T12:00:00Z", edited: false, can_undo: false, retired_at: null });
const routine = (id: string, label: string) => ({ id, label, prompt: "Say hello", schedule: "0 8 * * *", enabled: true, created_at: "2026-12-03T12:00:00Z", run_once: false, last_run_at: null, next_run_at: null, chat_id: null, bot_id: null });
const model = { model: "vendor/chat", default: "vendor/chat", picked: false, thinking: null, default_thinking: null };
const voice = { model: "vendor/voice", name: "Vendor Voice", default_name: "Vendor Voice", picked: false, voice: null };
const embeddings = { id: "vendor/embed", label: "Vendor Embed", dimensions: 3072, usd_per_million: 0.2, direct: false };
const jobs = ["chat", "sub_agents", "routines", "voice", "background", "skill_reviewer", "improvement_reviewer", "event_triage", "helpers", "decisions"];
const services = ["firecrawl", "eleven_labs", "mistral", "open_ai", "google", "fal", "venice", "zai", "meshy"];
/// An app with something on every page of Settings and in every list.
const full = {
  status: { link: "linked", signed_out: false, server: true, live: true, session: null },
  settings: {
    name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: true, pause_length: "normal", speak_replies: true, voice_sounds: true, show_avatar: true,
    mac: true, mac_access: { commands: true, screen: true }, privacy: { on: true, blocked: [] }, background: { on: true, bring_forward: true },
  },
  assistant: { address: "https://assistant.example.com", key: "example-key", source: "saved" },
  list_devices: { devices: [{ id: "d1", name: "build-box", kind: "desktop", primary: false, this_device: true }], server: "answered" },
  center_palette_index: { chats: [], memories: [], routines: [{ kind: "routine", id: "r2", title: "Evening note", detail: "", updated_at: null, archived: false, keys: ["evening note"] }] }, center_find_text: [],
  list_bots: [{ id: "b1", name: "Librarian", description: "Finds books", instructions: "", avatar_color: "sky", model: null, apps: [], mcp_servers: [], builtin_tools: [], enabled: true, created_at: "", updated_at: "" }],
  list_dashboards: [{ id: "x1", title: "Garden numbers", description: "", source: "", format: "openui", chat_id: null, created_at: "", updated_at: "" }],
  list_apps: [app("gmail", "Gmail", false), app("linear", "Linear", true)], list_app_accounts: [],
  list_mcp_servers: [{ id: "m1", name: "Bookshelf", url: "https://mcp.example.com", connected: true, sign_in: false, tools: [], icon_url: null, transport: { kind: "http", auth: { kind: "none" } }, process: null }],
  get_composio_integration: { configured: true, user_key: true, last4: "abcd" }, get_rayfish: { unavailable: null, networks: [] },
  get_tailscale: { unavailable: null, status: "signed_out", sign_in_url: null, tailnet: null, address: null, machines: [] },
  list_skills: [skill("s1", "Write letters"), skill("s2", "Pack a suitcase")], list_crons: [routine("r1", "Morning note"), routine("r2", "Evening note")], list_grants: [],
  list_secrets: [{ name: "EXAMPLE_TOKEN", hosts: ["api.example.com"], created_at: at, updated_at: at, unreadable: false, always: [] }],
  list_listeners: [],
  list_webhooks: { public_url: "https://hooks.example.com", http_listen: null, webhooks: [{ id: "w1", name: "Deploys", url: "https://hooks.example.com/webhooks/t1", custom_domain: null, has_secret: true, prompt: null, chat_id: null, bot_id: null, enabled: true, last_triggered_at: null, created_at: at, updated_at: at }] },
  custom_instructions: "", owner_models: { can_change: true, chat: model, voice: model, background: model, suggested: [], jobs: jobs.map(job => ({ job, follows: null, setting: model })) }, owner_model_choices: { models: [], decision_models: [] },
  provider_auth: { can_change: true, chatgpt_connected: true, chatgpt_email: null, openrouter_connected: true, openrouter_chat: true },
  server_keys: { can_change: true, keys: services.map(service => ({ service, configured: false, last4: null, source: null })) }, firecrawl_integration: { user_key: false, last4: null, server_key: false },
  voice_models: { can_change: true, input: voice, speech: voice, input_choices: [], speech_choices: [] },
  speaking_languages: { languages: [], automatic: [], choices: [{ code: "en", name: "English" }] },
  compaction_settings: { enabled: true, percent: 80, tokens: null }, embedding_settings: { models: [embeddings], default: embeddings.id, picked: null, current: embeddings.id, moving: null },
  routed_models: { uses: [{ purpose: "chat", label: "Chat", model: "vendor/chat", name: "Vendor Chat", tools: true }], served: [] }, model_privacy: { zdr: true, deny_data_collection: true },
  usage_breakdown: { rows: [{ subject: { kind: "agent", agent: "chat_turn", job: null }, totals: { calls: 1, input_tokens: 10, output_tokens: 1, cached_tokens: 0, cost: 0 }, tokens: [11] }], agents: ["chat_turn"], models: ["vendor/chat"] }, agent_log: { entries: [], next: null },
};

/// Types `query` into the palette and picks the row called `title`.
async function find(page: Page, query: string, title: string) {
  await page.keyboard.press("Meta+k");
  const dialog = page.getByRole("dialog", { name: "Search" });
  await dialog.getByRole("combobox").fill(query);
  await dialog.getByRole("option").filter({ has: page.locator(".t > span", { hasText: new RegExp(`^${title.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}$`) }) }).first().click();
  await expect(dialog).toHaveCount(0);
}

const settingsSheet = (page: Page) => page.getByRole("dialog", { name: "Settings" });
async function closeSettings(page: Page) {
  await settingsSheet(page).getByRole("button", { name: "Close settings" }).click();
  await expect(settingsSheet(page)).toHaveCount(0);
}

test("Add app opens the app search, ready to type", async ({ page }) => {
  await openDesktop(page, full);
  await page.keyboard.press("Meta+k");
  const dialog = page.getByRole("dialog", { name: "Search" });
  await dialog.getByRole("combobox").fill("add app");
  await expect(dialog.getByRole("option").first()).toContainText("Add app");
  await dialog.screenshot({ path: "test-results/palette-add-app.png" });
  await page.keyboard.press("Enter");
  await expect(settingsSheet(page).getByRole("searchbox", { name: "Search apps" })).toBeFocused();
});

test("commands start adding in Settings", async ({ page }) => {
  await openDesktop(page, full);
  const sheet = settingsSheet(page);

  await find(page, "new connection", "Add MCP server");
  await expect(sheet.locator("#mname")).toBeVisible();
  await closeSettings(page);

  await find(page, "gmail", "Connect Gmail");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command.startsWith("connect_")).map(call => call.args.slug))).toEqual(["gmail"]);
  await closeSettings(page);

  await find(page, "add secret", "Add secret");
  await expect(sheet.getByRole("form", { name: "Add a secret" }).getByLabel("Name")).toBeFocused();
  await closeSettings(page);

  await find(page, "new webhook", "Add webhook");
  await expect(sheet.getByRole("form", { name: "Add a webhook" }).getByLabel("Name")).toBeFocused();
});

test("a secret is added from the keyboard alone", async ({ page }) => {
  await openDesktop(page, { ...full, add_secret: { ...full.list_secrets[0], name: "NEW_TOKEN" } });
  await page.keyboard.press("Meta+k");
  const dialog = page.getByRole("dialog", { name: "Search" });
  await dialog.getByRole("combobox").fill("add secret");
  await expect(dialog.getByRole("option").first()).toContainText("Add secret");
  await page.keyboard.press("Enter");

  const sheet = settingsSheet(page), form = sheet.getByRole("form", { name: "Add a secret" });
  await expect(form.getByLabel("Name")).toBeFocused();
  await page.keyboard.type("NEW_TOKEN");
  await page.keyboard.press("Tab");
  await page.keyboard.type("fake-value");
  await page.keyboard.press("Tab");
  await page.keyboard.type("api.example.com");
  await page.keyboard.press("Meta+Enter");
  await expect(sheet.getByRole("group", { name: "NEW_TOKEN" })).toBeVisible();
  await expect(form).toHaveCount(0);
  expect(await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_secret").map(call => call.args))).toEqual([{ name: "NEW_TOKEN", value: "fake-value", hosts: ["api.example.com"] }]);
});

test("adding an API key lands on its row", async ({ page }) => {
  await openDesktop(page, full);
  await find(page, "add mistral key", "Mistral API key");
  const row = settingsSheet(page).getByRole("group", { name: "Mistral", exact: true });
  await expect(row).toBeInViewport();
  await expect(row.locator(":focus")).toHaveCount(1);
});

test("commands outside Settings do what they say", async ({ page }) => {
  await openDesktop(page, full);
  await find(page, "create routine", "New routine");
  await expect(page.locator("#nrlabel")).toBeVisible();

  await find(page, "dark mode", "Use the dark theme");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_appearance").length)).toBe(1);
  await expect.poll(() => page.evaluate(() => localStorage.getItem("thingy.skin"))).not.toBe("system");

  await find(page, "new agent", "New bot");
  await expect(page.getByRole("dialog", { name: "New bot" })).toBeVisible();
});

test("apps, webhooks and secrets open in Settings", async ({ page }) => {
  await openDesktop(page, full);
  const sheet = settingsSheet(page);

  await find(page, "linear", "Linear");
  await expect(sheet.getByRole("button", { name: "Back to Apps" })).toBeVisible();
  await closeSettings(page);

  await find(page, "bookshelf", "Bookshelf");
  await expect(sheet.getByRole("button", { name: "Back to Apps" })).toBeVisible();
  await closeSettings(page);

  await find(page, "deploys", "Deploys");
  await expect(sheet.getByRole("group", { name: "Deploys" })).toBeInViewport();
  await closeSettings(page);

  await find(page, "example_token", "EXAMPLE_TOKEN");
  await expect(sheet.getByRole("group", { name: "EXAMPLE_TOKEN" })).toBeInViewport();
});

test("skills, routines, dashboards and bots open on their own", async ({ page }) => {
  await openDesktop(page, full);
  await find(page, "suitcase", "Pack a suitcase");
  await expect(page.locator("#pane-box")).toContainText("Do it");

  await find(page, "evening", "Evening note");
  await expect(page.locator("#pane-box [aria-selected=true]")).toContainText("Evening note");

  await find(page, "garden", "Garden numbers");
  await expect(page.locator("#side").getByRole("button", { name: "Garden numbers" })).toHaveAttribute("aria-current", "true");

  await find(page, "librarian", "Librarian");
  await expect.poll(() => page.evaluate(() => document.querySelector("#side [aria-current=true]")?.textContent)).toContain("Librarian");
});

test("a page the server lists late still opens, on its form", async ({ page }) => {
  await openDesktop(page, full);
  await page.evaluate(() => { window.__navigation.hold("list_secrets"); });
  await find(page, "add secret", "Add secret");
  const sheet = settingsSheet(page);
  await expect(sheet.getByRole("switch", { name: "Launch at login" })).toBeVisible();
  await page.evaluate(() => { window.__navigation.release("list_secrets"); });
  await expect(sheet.getByRole("form", { name: "Add a secret" }).getByLabel("Name")).toBeFocused();
});

test("signed out, only what the app has without an account is found", async ({ page }) => {
  await openDesktop(page, { ...full, status: { link: "unlinked", signed_out: true, server: true, live: false, session: null } });
  await page.keyboard.press("Meta+k");
  const dialog = page.getByRole("dialog", { name: "Search" });
  await dialog.getByRole("combobox").fill("add");
  await expect(dialog.getByRole("option", { name: /Add app|Add secret|Connect/ })).toHaveCount(0);
  await dialog.getByRole("combobox").fill("launch");
  await expect(dialog.getByRole("option", { name: /Launch at login/ })).toBeVisible();
});

test("a setting opens scrolled to its row, with focus on its control", async ({ page }) => {
  await openDesktop(page, full);
  await find(page, "compaction", "Auto-compact");
  const control = settingsSheet(page).getByRole("switch", { name: "Auto-compact" });
  await expect(control).toBeFocused();
  await expect(control).toBeInViewport();
});

// A label that changes on its page fails here, so search never leads to a row that is not there.
for (const name of new Set(SETTINGS.map(entry => entry.path.page))) {
  test(`every ${name} setting is found and has its row`, async ({ page }) => {
    await openDesktop(page, full);
    const entries = SETTINGS.filter(entry => entry.path.page === name && entry.path.sub === null);
    const labels = entries.flatMap(entry => entry.rows.slice(0, 1));
    await find(page, entries[0].title, entries[0].title);
    await expect.poll(() => page.evaluate(names => {
      const shown = [...document.querySelectorAll(".dset-page :is(b, h3, .dsec, button, [aria-label])")]
        .flatMap(el => [el.getAttribute("aria-label"), [...el.childNodes].filter(node => node.nodeType === Node.TEXT_NODE).map(node => node.textContent).join("").trim()]);
      return names.filter(label => !shown.includes(label));
    }, labels)).toEqual([]);
    await closeSettings(page);

    await page.keyboard.press("Meta+k");
    const dialog = page.getByRole("dialog", { name: "Search" });
    for (const entry of entries) {
      await dialog.getByRole("combobox").fill(entry.title);
      await expect(dialog.locator(".t > span").getByText(entry.title, { exact: true }).first()).toBeVisible();
    }
  });
}
