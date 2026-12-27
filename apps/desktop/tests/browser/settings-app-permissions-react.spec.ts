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

test("late permission updates do not affect a reopened app", async ({ page }) => {
  const settings = await openApp(page);
  await page.evaluate(() => window.__navigation.hold("set_app_permissions"));
  await allow(settings).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_app_permissions"))).toBe(true);
  await page.keyboard.press("Escape");
  await settings.locator("[data-open=fastmail]").click();
  const toggle = allow(settings);
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await page.evaluate(() => window.__navigation.release("set_app_permissions"));
  await expect(toggle).toHaveAttribute("aria-checked", "false");
});

test("failed permission changes roll back and allow retry", async ({ page }) => {
  const settings = await openApp(page);
  await page.evaluate(() => window.__navigation.rejectOnce("set_app_permissions"));
  const toggle = allow(settings);
  await toggle.click();
  await expect(settings.getByText("Error: Requested test failure")).toBeVisible();
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await expect(toggle).toBeEnabled();
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_app_permissions").length)).toBe(2);
});

test("permission writes stay serialized across reopening", async ({ page }) => {
  const settings = await openApp(page);
  await page.evaluate(() => window.__navigation.hold("set_app_permissions"));
  await allow(settings).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_app_permissions").length)).toBe(1);
  await page.keyboard.press("Escape");
  await settings.locator("[data-open=fastmail]").click();
  const toggle = allow(settings);
  await expect(toggle).toBeDisabled();
  await page.evaluate(value => window.__navigation.respond("app_tools", value), { ...permissions, tools: [{ ...send, allowed: true }, ...permissions.tools.slice(1)] });
  await page.evaluate(() => window.__navigation.release("set_app_permissions"));
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  await expect(toggle).toBeEnabled();
  await choice(settings, "Send mail", "Ask").click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_app_permissions").length)).toBe(2);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_app_permissions").at(-1)?.args.allowed)).toEqual([]);
});

test("a stale read failure cannot replace a newer permissions refresh", async ({ page }) => {
  const settings = await openApp(page);
  await page.evaluate(() => window.__navigation.hold("set_app_permissions"));
  await allow(settings).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_app_permissions").length)).toBe(1);
  await page.keyboard.press("Escape");
  await page.evaluate(() => window.__navigation.holdNext("app_tools"));
  await settings.locator("[data-open=fastmail]").click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "app_tools").length)).toBe(2);
  await page.evaluate(value => window.__navigation.respond("app_tools", value), { ...permissions, tools: [{ ...send, allowed: true }, ...permissions.tools.slice(1)] });
  await page.evaluate(() => window.__navigation.release("set_app_permissions"));
  const toggle = allow(settings);
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  await expect(toggle).toBeEnabled();
  await page.evaluate(() => { window.__navigation.rejectOnce("app_tools"); window.__navigation.release("app_tools"); });
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "app_tools").length)).toBe(3);
  await expect(settings.getByText("Error: Requested test failure")).toHaveCount(0);
  await expect(toggle).toHaveAttribute("aria-checked", "true");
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

test("this Mac runs without asking and opens from Apps like an app", async ({ page }) => {
  const mac = { level: "allow", tools: [{ tool: "MAC_LOOK", name: "MAC_LOOK", label: "Read the screen", kind: "reads", allowed: true }, { tool: "MAC_CLICK", name: "MAC_CLICK", label: "Click", kind: "mac", allowed: false }] };
  await openDesktop(page, { settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [], app_tools: mac, list_app_accounts: [] });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await expect(settings.locator("[data-open=fastmail]")).toBeVisible();
  if (test.info().project.name === "Windows") return void await expect(settings.locator("[data-open=mac]")).toHaveCount(0);
  await settings.locator("[data-open=mac]").click();
  await expect(settings.locator("#plist").getByText("This Mac", { exact: true })).toBeVisible();
  await expect(settings.locator(".dset-crumbs").getByRole("img", { name: "This Mac" })).toBeVisible();
  await expect(choice(settings, "Click", "Allow")).toHaveAttribute("aria-checked", "true");
  await expect(settings.locator("#disconnect")).toHaveCount(0);
  expect(await page.evaluate(() => window.__navigation.calls().find(call => call.command === "app_tools")?.args.slug)).toBe("mac");
});

test("an app with many tools shows them all, with a search and their number", async ({ page }) => {
  const settings = await openApp(page);
  await page.evaluate(value => window.__navigation.respond("app_tools", value), { level: "ask", tools: Array.from({ length: 167 }, (_, n) => ({ tool: `T${n}`, name: `T${n}`, label: `Tool number ${n}`, kind: "acts", allowed: false })) });
  await page.keyboard.press("Escape");
  await settings.locator("[data-open=fastmail]").click();
  await expect(settings.locator(".dtool")).toHaveCount(167);
  await expect(settings.getByText("167", { exact: true })).toBeVisible();
  await settings.getByRole("searchbox", { name: "Search tools" }).fill("number 166");
  await expect(settings.locator(".dtool")).toHaveCount(1);
  await expect(settings.getByText("1 of 167")).toBeVisible();
  await expect(settings.getByRole("button", { name: "Back to Apps" })).toHaveCount(1);
});

test("an app's page outside Settings has an arrow back to the apps", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_apps: [app], list_mcp_servers: [], app_tools: permissions, list_app_accounts: [], center_palette_index: { actions: [{ kind: "action", id: "apps", title: "Apps", detail: "", updated_at: null, keys: ["apps"] }], settings: [], chats: [], memories: [], routines: [] }, center_find_text: [] });
  await page.getByRole("button", { name: /^Search/ }).click();
  await page.getByRole("dialog", { name: "Search" }).getByRole("combobox").fill("Apps");
  await page.keyboard.press("Enter");
  await page.locator("[data-open=fastmail]").click();
  await expect(page.locator("#plist")).toBeVisible();
  await page.getByRole("button", { name: "Back to Apps" }).click();
  await expect(page.locator("#plist")).toHaveCount(0);
  await expect(page.locator("[data-open=fastmail]")).toBeVisible();
});
