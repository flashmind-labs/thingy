import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const setting = { model: "vendor/chat-model", default: "vendor/chat-model", picked: false };
const owner = { can_change: true, chat: setting, voice: setting, suggested: [] };
const server = { zdr: true, quantizations: ["fp8", "fp16", "bf16", "fp32", "unknown"], sort: "throughput", allow_fallbacks: null, order: ["Alpha"], only: [], ignore: [] };
const routing = { model: "vendor/chat-model", routing: server, server, saved: false };
const endpoint = (provider: string, quantization: string, zdr: boolean, input_price: number) =>
  ({ provider, tag: `${provider.toLowerCase()}/${quantization}`, quantization, tools: true, zdr, input_price, output_price: input_price * 4, uptime: 99.5, context_length: 131_072 });
const endpoints = [endpoint("Alpha", "fp8", true, 0.3), endpoint("Beta", "fp4", true, 0.1), endpoint("Gamma", "unknown", true, 0.2), endpoint("Delta", "fp8", false, 0.15)];
const base = { status: linked, settings, list_devices: { devices: [], server: "answered" }, owner_models: owner, owner_model_choices: { models: [] } };
const shots = process.env.PROVIDERS_SCREENS;

async function openModels(page: import("@playwright/test").Page) {
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();
  return sheet.getByRole("group", { name: "Providers", exact: true });
}

test("Providers shows the server's routing, which endpoints pass, and saves an edit", async ({ page }) => {
  const saved = { ...server, ignore: ["Gamma"], quantizations: ["fp4", "fp8", "fp16", "bf16", "fp32", "unknown"] };
  await openDesktop(page, { ...base, provider_routing: routing, model_endpoints: endpoints, set_provider_routing: { ...routing, routing: saved, saved: true } });
  const providers = await openModels(page);

  await expect(providers.locator(".dslot-title .dtag")).toHaveText("server routing");
  await expect(providers.getByRole("group", { name: "Zero data retention" }).getByRole("button", { name: "Require" })).toHaveAttribute("aria-pressed", "true");
  await expect(providers.getByRole("group", { name: "Sort providers by" }).getByRole("button", { name: "Throughput" })).toHaveAttribute("aria-pressed", "true");
  // Alpha is preferred, so first; Beta serves fp4 and Delta keeps prompts.
  const table = providers.getByRole("table", { name: "OpenRouter providers" });
  await expect(table.locator("tbody th")).toHaveText(["Alpha", "Beta", "Delta", "Gamma"]);
  await expect(providers.locator("#providersPassing")).toHaveText("2 of 4 endpoints pass these filters.");
  await expect(table.getByRole("row", { name: "Beta" })).toContainText("fp4 not allowed");
  await expect(table.getByRole("row", { name: "Delta" })).toContainText("Keeps prompts");
  await expect(providers.locator("#providersSave")).toBeDisabled();
  if (shots) await providers.screenshot({ path: `${shots}/providers.png` });

  await providers.getByRole("group", { name: "Allowed quantizations" }).getByRole("button", { name: "fp4", exact: true }).click();
  await table.getByRole("group", { name: "Use Gamma" }).getByRole("button", { name: "Ignore" }).click();
  await expect(providers.locator("#providersPassing")).toHaveText("2 of 4 endpoints pass these filters.");
  await expect(table.getByRole("row", { name: "Gamma" })).toContainText("Ignored");
  await providers.locator("#providersSave").click();

  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "set_provider_routing").map(c => c.args))).toEqual([{ routing: saved }]);
  await expect(providers.locator(".dslot-title .dtag")).toHaveCount(0);
  await expect(providers.getByRole("button", { name: "Use server routing" })).toBeVisible();
});

test("a preferred provider moves in the order, and Discard drops the draft", async ({ page }) => {
  await openDesktop(page, { ...base, provider_routing: routing, model_endpoints: endpoints });
  const providers = await openModels(page);
  const table = providers.getByRole("table", { name: "OpenRouter providers" });
  await table.getByRole("group", { name: "Use Beta" }).getByRole("button", { name: "Prefer" }).click();
  const order = providers.getByRole("list", { name: "Preferred order" });
  await expect(order.getByRole("listitem")).toHaveText([/Alpha/, /Beta/]);
  await providers.getByRole("button", { name: "Move Beta up" }).click();
  await expect(order.getByRole("listitem")).toHaveText([/Beta/, /Alpha/]);
  await expect(table.locator("tbody th").first()).toHaveText("Beta");
  await providers.getByRole("button", { name: "Discard" }).click();
  await expect(order.getByRole("listitem")).toHaveText([/Alpha/]);
  await expect(providers.locator("#providersSave")).toBeDisabled();
});

test("Only narrows the providers to those picked", async ({ page }) => {
  await openDesktop(page, { ...base, provider_routing: routing, model_endpoints: endpoints });
  const providers = await openModels(page);
  await providers.getByRole("group", { name: "Use Gamma" }).getByRole("button", { name: "Only" }).click();
  await expect(providers.locator("#providersPassing")).toHaveText("1 of 4 endpoints pass these filters.");
  await expect(providers.getByRole("row", { name: "Alpha" })).toContainText("Not allowed");
  await expect(providers.locator("#providersSave")).toBeEnabled();
});

test("a server too old for provider routing shows no Providers section", async ({ page }) => {
  await openDesktop(page, { ...base, provider_routing: null, model_endpoints: [] });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Models/ }).click();
  await expect(sheet.locator("#model-chat")).toBeVisible();
  await expect(sheet.getByRole("group", { name: "Providers", exact: true })).toHaveCount(0);
});
