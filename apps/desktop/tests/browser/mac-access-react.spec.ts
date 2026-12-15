import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false, mac: true, use_mac: true };
const none = { accessibility: false, screen_recording: false, microphone: false };

/// Opens the window in the Quiet skin with `missing` reported at launch and `granted` as what
/// macOS answers each check.
async function openWith(page: Page, missing: string[], granted: { accessibility: boolean; screen_recording: boolean; microphone: boolean }) {
  await page.setViewportSize({ width: 1200, height: 800 });
  await page.addInitScript(() => localStorage.setItem("thingy.skin", "quiet"));
  await openDesktop(page, { settings, list_devices: { devices: [], server: "answered" }, desktop_access: missing, desktop_permissions: granted }, "simple");
  return page.getByRole("dialog", { name: "Let Thingy use this Mac" });
}

const called = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name), command);

test("with both missing the sheet walks through each permission", async ({ page }) => {
  const errors = pageErrors(page);
  const sheet = await openWith(page, ["Accessibility", "ScreenRecording"], none);
  await expect(sheet).toBeVisible();
  await expect(sheet.getByRole("listitem", { name: "Accessibility: off" })).toContainText("then turn on Thingy in the list");
  await expect(sheet.getByRole("listitem", { name: "Screen Recording: off" })).toBeVisible();
  await expect(sheet).toContainText("macOS may ask to quit and reopen Thingy");
  if (process.env.THINGY_SCREENS) await page.screenshot({ path: join(process.env.THINGY_SCREENS, "mac-access-sheet.png") });

  await sheet.getByRole("button", { name: "Allow Accessibility" }).click();
  await expect.poll(async () => (await called(page, "desktop_open_settings")).map(call => call.args.permission)).toEqual(["Accessibility"]);
  await expect(sheet.getByRole("button", { name: "Allow Accessibility" })).toHaveText("Open again");

  // The switch goes on in System Settings: the next check ticks the step off.
  await page.evaluate(() => window.__navigation.respond("desktop_permissions", { accessibility: true, screen_recording: false, microphone: false }));
  await expect(sheet.getByRole("listitem", { name: "Accessibility: on" })).toBeVisible();

  await expect(sheet.getByRole("button", { name: "Reopen Thingy" })).toHaveCount(0);
  await sheet.getByRole("button", { name: "Allow Screen Recording" }).click();
  await sheet.getByRole("button", { name: "Reopen Thingy" }).click();
  await expect.poll(async () => (await called(page, "desktop_relaunch")).length).toBe(1);

  // The microphone is asked for by macOS's own prompt, not a page of System Settings.
  await sheet.getByRole("button", { name: "Allow Microphone" }).click();
  await expect.poll(async () => (await called(page, "desktop_allow_microphone")).length).toBe(1);
  expect((await called(page, "desktop_open_settings")).map(call => call.args.permission)).toEqual(["Accessibility", "ScreenRecording"]);
  await page.evaluate(() => window.__navigation.respond("desktop_permissions", { accessibility: true, screen_recording: false, microphone: true }));
  await expect(sheet.getByRole("listitem", { name: "Microphone: on" })).toBeVisible();
  expect(errors).toEqual([]);
});

test("with one granted only the other is left to allow", async ({ page }) => {
  const sheet = await openWith(page, ["ScreenRecording"], { accessibility: true, screen_recording: false, microphone: true });
  await expect(sheet.getByRole("listitem", { name: "Accessibility: on" })).toBeVisible();
  await expect(sheet.getByRole("button", { name: "Allow Accessibility" })).toHaveCount(0);
  await expect(sheet.getByRole("button", { name: "Allow Screen Recording" })).toBeVisible();
});

test("the sheet closes once both are granted and stops checking", async ({ page }) => {
  const sheet = await openWith(page, ["ScreenRecording"], { accessibility: true, screen_recording: false, microphone: true });
  await expect(sheet).toBeVisible();
  await page.evaluate(() => window.__navigation.respond("desktop_permissions", { accessibility: true, screen_recording: true, microphone: true }));
  await expect(sheet).toHaveCount(0);
  const checks = (await called(page, "desktop_permissions")).length;
  await page.waitForTimeout(3200);
  expect((await called(page, "desktop_permissions")).length).toBe(checks);
});

test("Not now hides it for the launch and Settings opens it again", async ({ page }) => {
  const sheet = await openWith(page, ["Accessibility", "ScreenRecording"], none);
  await sheet.getByRole("button", { name: "Not now" }).click();
  await expect(sheet).toHaveCount(0);
  await page.evaluate(() => window.__navigation.emit("desktop-access", ["Accessibility"]));
  await expect(sheet).toHaveCount(0);

  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: "Set up…" }).click();
  await expect(page.getByRole("dialog", { name: "Settings" })).toHaveCount(0);
  await expect(sheet).toBeVisible();
  await expect(sheet.getByRole("listitem", { name: "Screen Recording: off" })).toBeVisible();
});

test("nothing missing shows no sheet", async ({ page }) => {
  const sheet = await openWith(page, [], { accessibility: true, screen_recording: true, microphone: true });
  await expect(page.getByRole("main").or(page.locator("#side")).first()).toBeVisible();
  await expect(sheet).toHaveCount(0);
});
