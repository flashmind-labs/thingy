import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const base = { settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_credentials: [], list_github_accounts: [], skill_sync_get: true };
async function openServer(page: Page, extra: Record<string, unknown>) {
  await openDesktop(page, { ...base, ...extra });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Thingy server", exact: true }).click();
  return settings;
}
const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
test("unlink requires confirmation and reports errors", async ({ page }) => {
  const devices = [{ id: "one", name: "This device", kind: "desktop", primary: false, this_device: true }];
  const settings = await openServer(page, { status: linked, list_devices: { devices, server: "answered" } });
  await settings.getByRole("button", { name: "Unlink this computer" }).click();
  await expect(settings.getByText("Unlink this computer?", { exact: true })).toBeVisible();
  await page.evaluate(() => window.__navigation.rejectOnce("unlink"));
  await settings.getByRole("button", { name: "Unlink", exact: true }).click();
  await expect(settings.locator("#unlinkErr")).toContainText("Requested test failure");
  await settings.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(settings.getByText("Unlink this computer?", { exact: true })).toHaveCount(0);
  await settings.getByRole("button", { name: "Unlink this computer" }).click();
  await expect(settings.locator("#unlinkErr")).toHaveText("");
});
