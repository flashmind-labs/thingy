import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const setting = (model: string) => ({ model, default: model, picked: false, thinking: null, default_thinking: null });
const owner = { can_change: true, chat: setting("vendor/chat-model"), voice: setting("vendor/chat-model"), background: setting("vendor/chat-model"), suggested: [], jobs: [] };
const server = { zdr: true, quantizations: ["fp8", "fp16", "bf16", "fp32", "unknown"], sort: null, allow_fallbacks: null, order: ["Alpha"], only: [], ignore: [] };
const routing = (model: string, r = server) => ({ model, routing: r, server: r, saved: false });
const endpoint = (provider: string, quantization: string, zdr: boolean, input_price: number, tools = true) =>
  ({ provider, tag: `${provider.toLowerCase()}/${quantization}`, quantization, tools, zdr, input_price, output_price: input_price * 4, uptime: 99.5, context_length: 131_072 });
const endpoints = [endpoint("Alpha", "fp8", true, 0.3), endpoint("Beta", "fp4", true, 0.1), endpoint("Gamma", "unknown", true, 0.2), endpoint("Delta", "fp8", false, 0.15), endpoint("Echo", "fp8", true, 0.12), endpoint("Fox", "fp8", true, 0.11, false)];
const embedding = { models: [{ id: "google/gemini-embedding-2", label: "Gemini Embedding 2", dimensions: 3072, usd_per_million: 0.2, direct: false }], default: "google/gemini-embedding-2", picked: null, current: "google/gemini-embedding-2", moving: null };
const routed = {
  uses: [
    { purpose: "chat", label: "Chat", model: "vendor/chat-model", name: "Vendor Chat", tools: true },
    { purpose: "live", label: "Live voice", model: "vendor/chat-model", name: "Vendor Chat", tools: true },
    { purpose: "background", label: "Memory keeper", model: "vendor/chat-model", name: "Vendor Chat", tools: true },
    { purpose: "embeddings", label: "Memory search", model: "google/gemini-embedding-2", name: "Gemini Embedding 2", tools: false },
  ],
  served: [
    { model: "vendor/chat-model", hosts: [{ provider: "Alpha", calls: 212 }, { provider: "Echo", calls: 37 }], calls: 249, last: "Echo" },
    { model: "google/gemini-embedding-2", hosts: [{ provider: "Google", calls: 8 }], calls: 8, last: "Google" },
  ],
};
const base = {
  status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, owner_model_choices: { models: [] },
  embedding_settings: embedding, routed_models: routed, model_privacy: { zdr: true, deny_data_collection: true },
  "provider_routing:vendor/chat-model": routing("vendor/chat-model"),
  "model_endpoints:vendor/chat-model": endpoints,
  "provider_routing:google/gemini-embedding-2": routing("google/gemini-embedding-2", { ...server, quantizations: [], order: [] }),
  "model_endpoints:google/gemini-embedding-2": [endpoint("Google", "unknown", true, 0.2, false)],
};

async function openModels(page: Page) {
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();
  return sheet;
}

const saves = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "set_provider_routing").map(c => c.args));

test("filters save at once and the order moves by drag or the arrow keys", async ({ page }) => {
  const two = { ...server, order: ["Alpha", "Echo"] };
  await openDesktop(page, { ...base, "provider_routing:vendor/chat-model": routing("vendor/chat-model", two), set_provider_routing: routing("vendor/chat-model", two) });
  const sheet = await openModels(page);
  const card = sheet.getByRole("group", { name: "Vendor Chat" });

  await card.getByRole("switch", { name: "Fallbacks" }).click();
  await card.getByRole("group", { name: "Precision" }).getByRole("button", { name: "fp4", exact: true }).click();
  await card.getByRole("combobox", { name: "Sort" }).selectOption({ label: "Price" });
  await expect(card.locator(".dhosts-sec").nth(1)).toHaveText("Also pass your filters (not used: fallbacks are off)");
  await card.getByRole("button", { name: "Reorder Echo" }).press("ArrowUp");
  await card.getByRole("button", { name: "Reorder Alpha" }).dragTo(card.getByRole("row", { name: "Echo" }));

  const all = { ...two, allow_fallbacks: false, quantizations: ["fp4", "fp8", "fp16", "bf16", "fp32", "unknown"], sort: "price" };
  await expect.poll(async () => (await saves(page)).map(s => (s as { routing: typeof server }).routing)).toEqual([
    { ...two, allow_fallbacks: false },
    { ...two, allow_fallbacks: false, quantizations: all.quantizations },
    all,
    // ArrowUp moves Echo first; dropping Alpha on Echo puts Alpha back in front.
    { ...all, order: ["Echo", "Alpha"] },
    { ...all, order: ["Alpha", "Echo"] },
  ]);
  await card.getByRole("searchbox", { name: "Find a host" }).fill("ech");
  await expect(card.locator("tbody tr[aria-label]")).toHaveText([/Echo/]);
});

test("privacy shows and saves with no model on OpenRouter", async ({ page }) => {
  await openDesktop(page, { ...base, routed_models: { uses: [], served: [] }, set_model_privacy: { zdr: false, deny_data_collection: true } });
  const sheet = await openModels(page);
  const privacy = sheet.getByRole("region", { name: "Privacy" });
  const zdr = privacy.getByRole("switch", { name: "Zero data retention" });

  await expect(zdr).toBeChecked();
  await expect(privacy.getByRole("switch", { name: "Block data collection" })).toBeChecked();
  await expect(sheet.getByRole("region", { name: "Hosts per model" })).toHaveCount(0);
  await zdr.click();
  await expect(zdr).not.toBeChecked();
  expect(await page.evaluate(() => window.__navigation.calls().filter(c => c.command === "set_model_privacy").map(c => c.args)))
    .toEqual([{ privacy: { zdr: false, deny_data_collection: true } }]);
});

test("a server too old for global privacy keeps the switch on each model", async ({ page }) => {
  await openDesktop(page, { ...base, model_privacy: null });
  const sheet = await openModels(page);

  await expect(sheet.getByRole("region", { name: "Privacy" })).toHaveCount(0);
  await expect(sheet.getByRole("group", { name: "Vendor Chat" }).getByRole("switch", { name: "Zero data retention" })).toBeVisible();
});
