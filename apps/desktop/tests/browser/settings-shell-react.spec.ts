import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const settingsValue = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const app = { slug: "fastmail", name: "Fastmail", description: "Mail", logo_url: null, connected: true, configured: true, kind: "fastmail" };
const withApp = { settings: settingsValue, list_devices: { devices: [], server: "answered" }, list_apps: [app], list_mcp_servers: [], app_permissions: { level: "ask", actions: [] }, list_app_accounts: [] };

test("Settings navigation survives refresh, supports subpages and cleans up", async ({ page }) => {
  await openDesktop(page, withApp);
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  const nav = settings.getByRole("navigation", { name: "Settings pages" });
  await expect(nav).toBeVisible();
  await expect(settings.locator(".dset-nav")).toHaveCount(1);
  await expect(settings.locator(".dset-body")).toHaveCount(1);
  const apps = nav.getByRole("button", { name: /^Apps/ });
  await apps.click();
  await apps.evaluate(el => { const nav = el.closest("nav"); if (nav) { nav.style.maxHeight = "100px"; nav.scrollTop = 35; } Reflect.set(window, "settingsNavButton", el); Reflect.set(window, "settingsNav", nav); });
  await page.evaluate(() => window.__navigation.emit("link-state", "linked"));
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "settings").length)).toBeGreaterThan(1);
  expect(await apps.evaluate(el => el === Reflect.get(window, "settingsNavButton") && document.activeElement === el)).toBe(true);
  expect(await nav.evaluate(el => el.scrollTop)).toBe(35);
  await nav.getByRole("button", { name: "Fastmail", exact: true }).click();
  await expect(settings.getByRole("button", { name: "Back to Apps" })).toBeVisible();
  await settings.getByRole("button", { name: "Back to Apps" }).click();
  await expect(apps).toHaveAttribute("aria-current", "true");
  await page.keyboard.press("Escape");
  await expect(settings).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => { const nav: unknown = Reflect.get(window, "settingsNav"); return nav instanceof HTMLElement && !nav.isConnected; })).toBe(true);
});

test("Escape returns from a nested page before closing Settings", async ({ page }) => {
  await openDesktop(page, withApp);
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  const nav = settings.getByRole("navigation", { name: "Settings pages" });
  const apps = nav.getByRole("button", { name: /^Apps/ });
  await apps.click();
  await nav.getByRole("button", { name: "Fastmail", exact: true }).click();
  await expect(settings.getByRole("button", { name: "Back to Apps" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(settings).toBeVisible();
  await expect(apps).toHaveAttribute("aria-current", "true");
  await page.keyboard.press("Escape");
  await expect(settings).toHaveCount(0);
});

test("with no account Settings lists General, Appearance and the server", async ({ page }) => {
  await openDesktop(page, { status: { link: "unlinked", signed_out: false, server: true, live: false, session: null }, settings: settingsValue, login_hosted: false, link_offer: { uri: "thingy://link/example", code: "ABCD-EFGH", qr_svg: "<svg></svg>", expires_in: 300 } });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const nav = page.getByRole("dialog", { name: "Settings" }).getByRole("navigation", { name: "Settings pages" });
  for (const name of ["General", "Appearance", "Thingy server"]) await expect(nav.getByRole("button", { name, exact: true })).toBeVisible();
  for (const name of ["Models", "Apps"]) await expect(nav.getByRole("button", { name, exact: true })).toHaveCount(0);
});

test("delayed empty model list reconciles navigation safely", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", error => errors.push(error.message));
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_devices: { devices: [], server: "answered" }, get_models: { choices: [{ id: "one", name: "One", input_price: null, output_price: null, sees_images: false, default: true }], selected: "one", thinking: "", auto: false, auto_available: false }, list_credentials: [], list_github_accounts: [], agent_accounts: { claude: null, codex_key: null, machines: [] } });
  await page.evaluate(() => { window.__navigation.respond("get_models", { choices: [], selected: "", thinking: "", auto: false, auto_available: false }); window.__navigation.holdNext("get_models"); });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  const nav = settings.getByRole("navigation", { name: "Settings pages" });
  await expect(nav.getByRole("button", { name: "Models", exact: true })).toBeVisible();
  await page.evaluate(() => window.__navigation.release("get_models"));
  await expect(nav.getByRole("button", { name: "Models", exact: true })).toHaveCount(0);
  await nav.getByRole("button", { name: "Appearance", exact: true }).click();
  await nav.getByRole("button", { name: "General", exact: true }).click();
  await expect(nav.getByRole("button", { name: "General", exact: true })).toHaveAttribute("aria-current", "true");
  expect(errors).toEqual([]);
});

test("Settings load failure replaces the placeholder and can recover in the same dialog", async ({ page }) => {
  await openDesktop(page, { status: { link: "unlinked", signed_out: true, server: false, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false } });
  await page.evaluate(() => window.__navigation.rejectOnce("settings"));
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await expect(settings.locator(".derr")).toContainText("Requested test failure");
  await expect(settings.locator(".dset-nav")).toHaveCount(0);
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(settings.getByRole("navigation", { name: "Settings pages" })).toBeVisible();
  await expect(settings.locator(".derr")).toHaveCount(0);
  await expect(settings.locator(".dset-nav")).toHaveCount(1);
});

test("closing Settings during its initial read disposes the frame and ignores the late reply", async ({ page }) => {
  await openDesktop(page, { status: { link: "unlinked", signed_out: true, server: false, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false } });
  await page.evaluate(() => window.__navigation.holdNext("settings"));
  const button = page.locator("#side").getByRole("button", { name: "Settings", exact: true });
  await button.click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await expect(settings.locator(".cc-skel")).toHaveCount(4);
  await page.keyboard.press("Escape");
  await expect(settings).toHaveCount(0);
  await expect(button).toBeFocused();
  await page.evaluate(() => window.__navigation.release("settings"));
  await expect(settings).toHaveCount(0);
  await button.click();
  await expect(settings.getByRole("navigation", { name: "Settings pages" })).toBeVisible();
  await expect(settings.locator(".cc-skel")).toHaveCount(0);
});
