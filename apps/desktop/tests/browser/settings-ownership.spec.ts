import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const app = { slug: "mail", name: "Mail", description: "Messages", logo_url: null, connected: true, configured: true, kind: "composio" };
const base = {
  status: { link: "linked", signed_out: false, server: true, live: false, session: null },
  settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false },
  list_machines: [], list_devices: { devices: [], server: "answered" }, list_credentials: [], list_github_accounts: [],
  cli_logins: { github: { state: "missing" }, forgejo: [] }, list_apps: [app], list_mcp_servers: [],
  agent_accounts: { claude: null, codex_key: null, machines: [] },
};

async function openSettings(page: Page, responses: Record<string, unknown> = base) {
  await openDesktop(page, responses);
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  return page.getByRole("dialog", { name: "Settings" });
}
const count = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).length, command);

test("section hosts and focused controls survive answers that redraw the sheet", async ({ page }) => {
  const settings = await openSettings(page);
  const general = settings.locator("#set-general");
  const control = general.getByRole("switch").first();
  await control.focus();
  await general.evaluate(node => Reflect.set(window, "generalHost", node));
  await control.evaluate(node => Reflect.set(window, "generalControl", node));
  const reads = await count(page, "list_apps");
  await page.evaluate(() => window.__navigation.emit("link-state", "linked"));
  await expect.poll(() => count(page, "list_apps")).toBeGreaterThan(reads);
  expect(await general.evaluate(node => node === Reflect.get(window, "generalHost"))).toBe(true);
  expect(await control.evaluate(node => node === Reflect.get(window, "generalControl") && node === document.activeElement)).toBe(true);
});

test("Apps renders inside its page host and leaves it with the sheet", async ({ page }) => {
  const settings = await openSettings(page);
  await settings.getByRole("button", { name: /^Apps/ }).click();
  const host = settings.locator("#set-apps-host");
  await expect(host.locator("#apps-react #alist")).toBeVisible();
  await host.evaluate(node => Reflect.set(window, "appsHost", node));
  await settings.locator("#apps-react").evaluate(node => Reflect.set(window, "appsView", node));
  const reads = await count(page, "list_apps");
  await page.evaluate(() => window.__navigation.emit("mcp-signed-in", null));
  await expect.poll(() => count(page, "list_apps")).toBeGreaterThan(reads);
  expect(await settings.locator("#apps-react").evaluate(node => node === Reflect.get(window, "appsView"))).toBe(true);
  await page.keyboard.press("Escape");
  await expect(settings).toHaveCount(0);
  expect(await page.evaluate(() => { const node: unknown = Reflect.get(window, "appsHost"); return node instanceof HTMLElement ? node.isConnected : null; })).toBe(false);
});

test("the bar's Settings has no Models section", async ({ page }) => {
  await openDesktop(page, base);
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#bar > *").first()).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("bar-shown", "settings"));
  await expect(page.locator("#set-general")).toBeVisible();
  await expect(page.locator("#set-apps")).toBeVisible();
  await expect(page.locator("#set-models-sec")).toHaveCount(0);
  expect(await count(page, "get_models")).toBe(0);
});
