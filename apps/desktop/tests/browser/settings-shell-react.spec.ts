import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const settingsValue = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const app = { slug: "fastmail", name: "Fastmail", description: "Mail", logo_url: null, connected: true, configured: true, kind: "fastmail" };
const withApp = { settings: settingsValue, list_devices: { devices: [], server: "answered" }, list_apps: [app], list_mcp_servers: [], app_permissions: { level: "ask", actions: [] }, list_app_accounts: [] };

test("Escape returns from a nested page before closing Settings", async ({ page }) => {
  await openDesktop(page, withApp);
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  const nav = settings.getByRole("navigation", { name: "Settings pages" });
  const apps = nav.getByRole("button", { name: /^Apps/ });
  await apps.click();
  await settings.locator('.dset-body [data-open="fastmail"]').click();
  await expect(settings.getByRole("button", { name: "Back to Apps" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(settings).toBeVisible();
  await expect(apps).toHaveAttribute("aria-current", "true");
  await page.keyboard.press("Escape");
  await expect(settings).toHaveCount(0);

  // Settings is a page beside the sidebar, which still goes to other pages.
  const side = page.locator("#side"), row = side.getByRole("button", { name: "Settings", exact: true });
  await row.click();
  await expect(row).toHaveAttribute("aria-current", "true");
  await side.getByRole("button", { name: "New chat", exact: true }).first().click();
  await expect(settings).toHaveCount(0);
  await expect(row).not.toHaveAttribute("aria-current", "true");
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
