import { expect, test, type Locator, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const app = { slug: "fastmail", name: "Fastmail", description: "Mail", logo_url: null, connected: true, configured: true, kind: "fastmail" };
const send = { tool: "send", name: "send", label: "Send mail", kind: "acts", allowed: false };
const permissions = { level: "ask", tools: [send, { tool: "read", name: "read", label: "Read mail", kind: "reads", allowed: true }, { tool: "delete", name: "delete", label: "Delete mail", kind: "destroys", allowed: false }] };
const choice = (settings: Locator, label: string, name: "Allow" | "Ask") => settings.getByRole("radiogroup", { name: label }).getByRole("radio", { name, exact: true });
const allow = (settings: Locator) => choice(settings, "Send mail", "Allow");
async function openApp(page: Page) {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [], app_tools: permissions, list_app_accounts: [{ id: "one", address: "sample@example.test" }, { id: "two", address: "other@example.test" }] });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.locator("[data-open=fastmail]").click();
  await expect(allow(settings)).toBeVisible();
  // The breadcrumb is the page's only title.
  await expect(settings.locator(".dset-crumbs .dalogo")).toBeVisible();
  await expect(settings.locator(".dhead")).toHaveCount(0);
  return settings;
}
test("permissions update in place and account removal requires confirmation", async ({ page }) => {
  const settings = await openApp(page);
  const toggle = allow(settings);
  await toggle.focus();
  await toggle.evaluate(el => Reflect.set(window, "permissionToggle", el));
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  expect(await toggle.evaluate(el => el === Reflect.get(window, "permissionToggle") && document.activeElement === el)).toBe(true);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_app_permissions" && call.args.slug === "fastmail" && JSON.stringify(call.args.allowed) === JSON.stringify(["send"])))).toBe(true);
  const row = settings.locator(".daction").filter({ hasText: "sample@example.test" });
  await row.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(row.getByText("Thingy stops using this account")).toBeVisible();
  await row.getByRole("button", { name: "Remove", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "remove_app_account" && call.args.id === "one"))).toBe(true);
});

test("tools are grouped by what they do, and a tool that deletes runs freely only once confirmed", async ({ page }) => {
  const settings = await openApp(page);
  await expect(settings.locator(".dsec", { hasText: "Asks first" })).toBeVisible();
  await expect(settings.locator(".dsec", { hasText: "Always asks" })).toBeVisible();
  await expect(settings.locator(".dsec", { hasText: "Runs without asking" })).toBeVisible();
  await expect(settings.locator("[data-tool=read]").getByText("Allowed", { exact: true })).toBeVisible();
  await choice(settings, "Delete mail", "Allow").click();
  const row = settings.locator("[data-tool=delete]");
  await expect(row).toContainText("Runs without asking, even when it sends or deletes");
  await row.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(choice(settings, "Delete mail", "Ask")).toHaveAttribute("aria-checked", "true");
  expect(await page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_app_permissions"))).toBe(false);
  await choice(settings, "Delete mail", "Allow").click();
  if (process.env.TOOL_PERMISSIONS_SCREEN) await settings.screenshot({ path: process.env.TOOL_PERMISSIONS_SCREEN });
  await row.getByRole("button", { name: "Allow", exact: true }).click();
  await expect(choice(settings, "Delete mail", "Allow")).toHaveAttribute("aria-checked", "true");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_app_permissions").at(-1)?.args.allowed)).toEqual(["delete"]);
});
